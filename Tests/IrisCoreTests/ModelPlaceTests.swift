import Foundation
import Testing
@testable import IrisCore

/// The folder the person chose for the models: what it can take, and what's said when it can't.
struct ModelPlaceTests {
    private func folder() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("iris-place-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    @Test func aMissingFolderIsADriveThatIsntConnected() throws {
        let gone = ModelPlace(folder: URL(fileURLWithPath: "/nowhere/Iris Models"), drive: "Samsung T7")
        #expect(!gone.isThere)
        #expect(throws: ModelPlaceError.away(drive: "Samsung T7")) { try gone.checkThere() }
        // Away is said before anything about room, and the folder is never made.
        #expect(throws: ModelPlaceError.away(drive: "Samsung T7")) {
            try gone.checkRoom(bytes: 10, largest: 10, spare: 0, free: 0)
        }
        #expect(!FileManager.default.fileExists(atPath: "/nowhere"))
    }

    @Test func aFileIsNotAFolder() throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("x")
        try Data([1]).write(to: file)
        #expect(!ModelPlace(folder: file, drive: "T7").isThere)
    }

    @Test func roomCountsTheSpareAndTheFormatsLimit() throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        let fat = ModelPlace(folder: dir, drive: "STICK", largestFile: 4_294_967_295)
        // Iris's biggest model is one file over FAT32's limit; the others fit.
        #expect(throws: ModelPlaceError.cantHold(drive: "STICK")) {
            try fat.checkRoom(bytes: 4_770_000_000, largest: 4_570_000_000, spare: 0, free: .max)
        }
        try fat.checkRoom(bytes: 1_080_000_000, largest: 1_080_000_000, spare: 500, free: 1_080_000_500)
        #expect(throws: ModelPlaceError.noRoom(needed: 1_080_000_500, free: 1_080_000_499, drive: "STICK")) {
            try fat.checkRoom(bytes: 1_080_000_000, largest: 1_080_000_000, spare: 500, free: 1_080_000_499)
        }
        // Free space that can't be read never blocks.
        try fat.checkRoom(bytes: 1, largest: 1, spare: 1, free: nil)
        #expect((fat.freeBytes() ?? 0) > 0)
    }

    @Test func fileErrorsAreReadInTheDrivesTerms() throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        let here = ModelPlace(folder: dir, drive: "T7")
        let gone = ModelPlace(folder: dir.appendingPathComponent("no"), drive: "T7")
        let readOnly = NSError(domain: NSPOSIXErrorDomain, code: 30)
        let wrapped = NSError(domain: NSCocoaErrorDomain, code: 4, userInfo: [NSUnderlyingErrorKey: readOnly])
        #expect(ModelPlaceError.reading(wrapped, at: here) == .noAccess(drive: "T7"))
        #expect(ModelPlaceError.reading(CocoaError(.fileWriteVolumeReadOnly), at: here) == .noAccess(drive: "T7"))
        #expect(ModelPlaceError.reading(NSError(domain: "x", code: 1), at: here) == nil)
        // Whatever a load trips over once the drive has gone, the drive is why.
        #expect(ModelPlaceError.reading(NSError(domain: "x", code: 1), at: gone) == .away(drive: "T7"))

        // ENOSPC, EFBIG, Cocoa out-of-space, and curl exit 23 map cleanly and never produce "0.0 GB".
        let enospc = NSError(domain: NSPOSIXErrorDomain, code: 28)
        if case .noRoom(let needed, _, let drive) = ModelPlaceError.reading(enospc, at: here) {
            #expect(needed == nil)
            #expect(drive == "T7")
        } else {
            Issue.record("Expected .noRoom for ENOSPC")
        }
        let efbig = NSError(domain: NSPOSIXErrorDomain, code: 27)
        #expect(ModelPlaceError.reading(efbig, at: here) == .cantHold(drive: "T7"))

        let oos = ModelPlaceError.reading(CocoaError(.fileWriteOutOfSpace), at: here)
        #expect(oos != nil)
        if let oos {
            let failure = ModelFailure(oos)
            #expect(!failure.sentence.contains("0.0 GB"))
            #expect(!failure.sentence.contains("in Settings"))
        }

        // curl exit 23 (CURLE_WRITE_ERROR)
        let curlFull = ModelPlaceError.reading(CurlDownload.Failure.stopped(23, "Failed writing body: No space left on device"), at: here)
        if case .noRoom(let needed, _, let drive) = curlFull {
            #expect(needed == nil && drive == "T7")
        } else {
            Issue.record("Expected .noRoom for curl 23 no space")
        }
        #expect(ModelPlaceError.reading(CurlDownload.Failure.stopped(23, "File too large"), at: here) == .cantHold(drive: "T7"))
        #expect(ModelPlaceError.reading(CurlDownload.Failure.stopped(23, "Permission denied"), at: here) == .noAccess(drive: "T7"))
    }

    @Test func everyProblemNamesTheDriveNeverSaysInSettingsOrZeroGB() {
        let all: [ModelPlaceError] = [
            .away(drive: "drive D:"),
            .cantHold(drive: "drive D:"),
            .noAccess(drive: "drive D:"),
            .noRoom(needed: 5_070_000_000, free: 1_200_000_000, drive: "drive D:"),
            .noRoom(needed: nil, free: 12_000_000, drive: "drive D:"),
            .noRoom(needed: nil, free: nil, drive: "drive D:"),
        ]
        for error in all {
            let failure = ModelFailure(error)
            #expect(failure.sentence.lowercased().contains("drive d:"))
            #expect(failure.sentence.first?.isUppercase == true)
            #expect(failure.sentence == failure.nextStep)
            #expect(!failure.sentence.contains("in Settings"))
            #expect(!failure.sentence.contains("0.0 GB"))
            #expect(!failure.canRetry)
            #expect(!ProblemNote(failure).note.isEmpty)
        }
        #expect(ModelFailure(all[3]).sentence.contains("5.1 GB") && ModelFailure(all[3]).sentence.contains("1.2 GB"))
        #expect(ModelFailure(all[4]).sentence.contains("12 MB"))
        for bytes: Int64 in [0, 1, 500_000, 10_000_000, 999_000_000, 1_000_000_000, 4_570_000_000] {
            #expect(ModelPlace.formatBytes(bytes) != "0.0 GB")
        }
    }

    @Test func nativePathsUseNativeSeparators() {
        #expect(ModelPlace.nativePath(from: "/C:/Users/me/Iris Models/", isWindows: true) == #"C:\Users\me\Iris Models"#)
        #expect(ModelPlace.nativePath(from: "C:/Users/me/Iris Models", isWindows: true) == #"C:\Users\me\Iris Models"#)
        #expect(ModelPlace.nativePath(from: "D:/", isWindows: true) == #"D:\"#)
        #expect(ModelPlace.nativePath(from: "/Volumes/T7/Iris Models/", isWindows: false) == "/Volumes/T7/Iris Models")
        #expect(ModelPlace.nativePath(from: "/", isWindows: false) == "/")
        #expect(ModelPlace.nativeRelativePath("a/b/c.safetensors", isWindows: true) == #"a\b\c.safetensors"#)
        #expect(ModelPlace.nativeRelativePath("a/b/c.safetensors", isWindows: false) == "a/b/c.safetensors")
    }

    @Test func fileHashingMatchesKnownDigestsAndRejectsDirectories() throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        let empty = dir.appendingPathComponent("empty.bin")
        try Data().write(to: empty)
        #expect(try IrisSHA256.hashFile(at: empty) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")

        let abc = dir.appendingPathComponent("abc.bin")
        try Data("abc".utf8).write(to: abc)
        #expect(try IrisSHA256.hashFile(at: abc) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")

        let link = dir.appendingPathComponent("link.bin")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: abc)
        #expect(try IrisSHA256.hashFile(at: link) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")

        #expect(throws: Error.self) { _ = try IrisSHA256.hashFile(at: dir) }
        #expect(throws: Error.self) { _ = try IrisSHA256.hashFile(at: dir.appendingPathComponent("missing")) }
    }

    @Test func knownFilesReadsMetadataAndFallsBackToDisk() throws {
        let hub = try folder()
        defer { try? FileManager.default.removeItem(at: hub) }
        let repo = "models--org--demo"
        let rev = "deadbeef"
        let snap = hub.appendingPathComponent("\(repo)/snapshots/\(rev)")
        let metaDir = hub.appendingPathComponent(".metadata/\(repo)")
        try FileManager.default.createDirectory(at: snap, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: metaDir, withIntermediateDirectories: true)

        let oid = String(repeating: "a", count: 64)
        let manifest = """
        {"entries":[
          {"path":"model.safetensors","type":"file","size":1024,"lfs":{"oid":"\(oid)","size":1024}},
          {"path":"config.json","type":"file","size":12},
          {"path":"README.md","type":"file","size":99}
        ]}
        """
        let metaFile = metaDir.appendingPathComponent("\(rev).json")
        try Data(manifest.utf8).write(to: metaFile)
        // Paths come back with the separators of the computer they're on: "\\" on Windows.
        func native(_ name: String) -> String { ModelPlace.nativeRelativePath("\(repo)/snapshots/\(rev)/\(name)") }
        let files = ModelFiles.knownFiles(in: hub, repoFolderName: repo, revision: rev)
        #expect(files.count == 2)
        #expect(files[0] == ModelFiles.KnownFile(path: native("model.safetensors"), bytes: 1024, sha256: oid))
        #expect(files[1] == ModelFiles.KnownFile(path: native("config.json"), bytes: 12, sha256: nil))

        // Without metadata, falls back to snapshot files on disk with sha256 == nil.
        try FileManager.default.removeItem(at: metaFile)
        try Data(repeating: 1, count: 42).write(to: snap.appendingPathComponent("model.safetensors"))
        let diskFiles = ModelFiles.knownFiles(in: hub, repoFolderName: repo, revision: rev)
        #expect(diskFiles == [ModelFiles.KnownFile(path: native("model.safetensors"), bytes: 42, sha256: nil)])
    }
}

/// curl into "<name>.part" beside the file, from a `file:` address so no network is needed.
struct CurlDownloadTests {
    @Test func aFailedRenameDoesNotDeleteThePreviousModel() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("iris-finish-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("model.gguf")
        let previous = Data("working copy".utf8)
        try previous.write(to: file)

        let part = file.appendingPathExtension("part")
        #expect(throws: (any Error).self) { try CurlDownload.finish(part, as: file) }
        #expect(try Data(contentsOf: file) == previous)

        let downloaded = Data("new copy".utf8)
        try downloaded.write(to: part)
        try CurlDownload.finish(part, as: file)
        #expect(try Data(contentsOf: file) == downloaded)
        #expect(!FileManager.default.fileExists(atPath: part.path))

        // A folder at the destination must never be deleted to make room for a file.
        try downloaded.write(to: part)
        #expect(throws: (any Error).self) { try CurlDownload.finish(part, as: dir) }
        #expect(try Data(contentsOf: file) == downloaded)
        #expect(try Data(contentsOf: part) == downloaded)
    }

    @Test func fetchesWholeResumesAndRefusesTheWrongSize() async throws {
        guard CurlDownload.binary != nil else { return }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("iris-curl-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let source = dir.appendingPathComponent("source"), file = dir.appendingPathComponent("a model.gguf")
        let bytes = Data((0..<200_000).map { UInt8($0 % 251) })
        try bytes.write(to: source)

        let part = try await CurlDownload.fetch(source, toPartOf: file, bytes: 200_000) { _ in }
        #expect(part.lastPathComponent == "a model.gguf.part")
        #expect(!FileManager.default.fileExists(atPath: file.path))
        try CurlDownload.finish(part, as: file)
        #expect(try Data(contentsOf: file) == bytes)

        // A download that stopped carries on from where it was.
        try bytes.prefix(70_000).write(to: file.appendingPathExtension("part"))
        let resumed = try await CurlDownload.fetch(source, toPartOf: file, bytes: 200_000) { _ in }
        #expect(try Data(contentsOf: resumed) == bytes)
        // Whole already, only the name missing: nothing is asked for (no such address).
        let again = try await CurlDownload.fetch(dir.appendingPathComponent("gone"), toPartOf: file, bytes: 200_000) { _ in }
        #expect(again == resumed)
        try FileManager.default.removeItem(at: resumed)

        await #expect(throws: CurlDownload.Failure.wrongSize) {
            _ = try await CurlDownload.fetch(source, toPartOf: file, bytes: 150_000) { _ in }
        }
        #expect(CurlDownload.size(of: file.appendingPathExtension("part")) == nil)
    }

    #if !os(Windows)
    @Test func exit33ClearsBrokenPartAndRetriesFromZero() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("iris-curl-33-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("m.gguf")
        let part = file.appendingPathExtension("part")
        try Data("stale".utf8).write(to: part)

        // Fake curl: fails with exit 33 when `-C` is passed; writes 10 bytes when started fresh.
        let fakeCurl = dir.appendingPathComponent("fake-curl.sh")
        let script = """
        #!/bin/sh
        out=""
        has_c=0
        while [ $# -gt 0 ]; do
          case "$1" in
            -C) has_c=1; shift 2 ;;
            -o) out="$2"; shift 2 ;;
            *) shift ;;
          esac
        done
        if [ "$has_c" = "1" ]; then
          echo "HTTP range error" >&2
          exit 33
        fi
        printf '0123456789' > "$out"
        exit 0
        """
        try Data(script.utf8).write(to: fakeCurl)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: fakeCurl.path)

        let got = try await CurlDownload.fetch(URL(string: "https://example.invalid/m.gguf")!, toPartOf: file, bytes: 10, curl: fakeCurl) { _ in }
        #expect(try Data(contentsOf: got) == Data("0123456789".utf8))
    }

    @Test func cancellingKillsChildImmediatelyAndLeavesNoOrphan() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("iris-curl-kill-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("slow.gguf")
        let pidFile = dir.appendingPathComponent("child.pid")

        let fakeCurl = dir.appendingPathComponent("slow-curl.sh")
        let script = """
        #!/bin/sh
        echo $$ > "\(pidFile.path)"
        exec /bin/sleep 30
        """
        try Data(script.utf8).write(to: fakeCurl)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: fakeCurl.path)

        let task = Task {
            try await CurlDownload.fetch(URL(string: "https://example.invalid/slow.gguf")!, toPartOf: file, bytes: 100, curl: fakeCurl) { _ in }
        }
        // Wait until the child has recorded its PID. A new script's first start can take a while on a
        // busy Mac, so this only gives up when it never comes.
        for _ in 0..<1200 {
            if FileManager.default.fileExists(atPath: pidFile.path) { break }
            try await Task.sleep(nanoseconds: 25_000_000)
        }
        let pidText = try String(contentsOf: pidFile, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
        let pid = try #require(Int32(pidText))
        task.cancel()
        _ = try? await task.value

        // Child must already be dead (kill(pid, 0) fails with ESRCH).
        #expect(kill(pid, 0) != 0)
    }
    #endif
}
