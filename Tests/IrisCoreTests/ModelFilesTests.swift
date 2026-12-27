import Foundation
import Testing
@testable import IrisCore

@Suite struct ModelFilesTests {
    private func hubRepo() throws -> (hub: URL, repo: URL) {
        let hub = FileManager.default.temporaryDirectory.appendingPathComponent("hf-hub-\(UUID().uuidString)")
        let repo = hub.appendingPathComponent("models--test--model")
        try FileManager.default.createDirectory(at: repo.appendingPathComponent("blobs"), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: repo.appendingPathComponent("snapshots/abc"), withIntermediateDirectories: true)
        return (hub, repo)
    }

    private func repo() throws -> URL {
        try hubRepo().repo
    }

    private func link(_ repo: URL, _ name: String, data: Data, revision: String = "abc") throws {
        let blobName = "\(revision)-\(name)-blob"
        let blob = repo.appendingPathComponent("blobs/\(blobName)")
        try data.write(to: blob)
        let dest = repo.appendingPathComponent("snapshots/\(revision)/\(name)")
        try? FileManager.default.removeItem(at: dest)
        try FileManager.default.createSymbolicLink(at: dest, withDestinationURL: blob)
    }

    private func link(_ repo: URL, _ name: String, bytes: Int, revision: String = "abc") throws {
        try link(repo, name, data: Data(repeating: 1, count: bytes), revision: revision)
    }

    private func linkRequiredSupportFiles(_ repo: URL, revision: String = "abc") throws {
        try link(repo, "config.json", data: Data(#"{"model_type":"qwen3_5"}"#.utf8), revision: revision)
        try link(repo, "tokenizer_config.json", data: Data(#"{"tokenizer_class":"Qwen2Tokenizer"}"#.utf8), revision: revision)
        try link(repo, "tokenizer.json", data: Data(#"{"version":"1.0"}"#.utf8), revision: revision)
    }

    /// The bug: a download that stopped past halfway left a big `.incomplete` blob, and the
    /// byte count called the model downloaded.
    @Test func aStoppedDownloadIsNotOnDisk() throws {
        let r = try repo()
        try Data(repeating: 1, count: 4096).write(to: r.appendingPathComponent("blobs/etag.incomplete"))
        try linkRequiredSupportFiles(r)
        #expect(!ModelFiles.complete(in: r))
    }

    /// A concurrent snapshot download can link `model.safetensors` before `tokenizer.json` or
    /// `config.json` finish (or after one of them fails); weights alone must not count as on disk.
    @Test func weightsWithoutConfigOrTokenizerAreNotOnDisk() throws {
        let r = try repo()
        try link(r, "model.safetensors", bytes: 100)
        #expect(!ModelFiles.complete(in: r))

        try link(r, "config.json", data: Data(#"{"model_type":"qwen3_5"}"#.utf8))
        #expect(!ModelFiles.complete(in: r))

        try link(r, "tokenizer_config.json", data: Data(#"{"tokenizer_class":"Qwen2Tokenizer"}"#.utf8))
        #expect(!ModelFiles.complete(in: r))

        try link(r, "tokenizer.json", data: Data(#"{"version":"1.0"}"#.utf8))
        #expect(ModelFiles.complete(in: r))
    }

    @Test func aSingleWeightFileLinkedWithSupportFilesIsOnDisk() throws {
        let r = try repo()
        try link(r, "model.safetensors", bytes: 10)
        try linkRequiredSupportFiles(r)
        #expect(ModelFiles.complete(in: r))
    }

    @Test func shardedWeightsNeedEveryShard() throws {
        let r = try repo()
        try linkRequiredSupportFiles(r)
        let index = #"{"weight_map":{"a":"model-00001.safetensors","b":"model-00002.safetensors"}}"#
        try Data(index.utf8).write(to: r.appendingPathComponent("snapshots/abc/model.safetensors.index.json"))
        try link(r, "model-00001.safetensors", bytes: 10)
        #expect(!ModelFiles.complete(in: r))
        try link(r, "model-00002.safetensors", bytes: 10)
        #expect(ModelFiles.complete(in: r))
    }

    @Test func corruptShardIndexIsNotOnDiskEvenIfSingleWeightExists() throws {
        let r = try repo()
        try linkRequiredSupportFiles(r)
        try link(r, "model.safetensors", bytes: 10)
        try Data("not json".utf8).write(to: r.appendingPathComponent("snapshots/abc/model.safetensors.index.json"))
        #expect(!ModelFiles.complete(in: r))
    }

    @Test func manifestRequiresEveryMatchingFileAtExpectedSize() throws {
        let (hub, r) = try hubRepo()
        let fm = FileManager.default
        let configData = Data(#"{"model_type":"qwen3_5"}"#.utf8)
        let tokCfgData = Data(#"{"tokenizer_class":"Qwen2Tokenizer"}"#.utf8)
        let tokData = Data(#"{"version":"1.0"}"#.utf8)
        let jinjaData = Data("{{ prompt }}".utf8)
        let weightsSize = 128

        let metaDir = hub.appendingPathComponent(".metadata/\(r.lastPathComponent)")
        try fm.createDirectory(at: metaDir, withIntermediateDirectories: true)
        let manifest = """
        {"entries":[
          {"path":"README.md","type":"file","size":999},
          {"path":"config.json","type":"file","size":\(configData.count)},
          {"path":"tokenizer_config.json","type":"file","size":\(tokCfgData.count)},
          {"path":"tokenizer.json","type":"file","size":\(tokData.count)},
          {"path":"chat_template.jinja","type":"file","size":\(jinjaData.count)},
          {"path":"model.safetensors","type":"file","size":\(weightsSize),"lfs":{"size":\(weightsSize)}}
        ]}
        """
        try Data(manifest.utf8).write(to: metaDir.appendingPathComponent("abc.json"))

        // Missing chat_template.jinja -> incomplete despite weights + tokenizer present.
        try link(r, "config.json", data: configData)
        try link(r, "tokenizer_config.json", data: tokCfgData)
        try link(r, "tokenizer.json", data: tokData)
        try link(r, "model.safetensors", bytes: weightsSize)
        #expect(!ModelFiles.complete(in: r, revision: "abc"))

        // Truncated weights -> incomplete even once chat_template.jinja is linked.
        try link(r, "chat_template.jinja", data: jinjaData)
        try link(r, "model.safetensors", bytes: weightsSize - 10)
        #expect(!ModelFiles.complete(in: r, revision: "abc"))

        // Exact expected sizes for every matching entry -> complete (README.md not required).
        try link(r, "model.safetensors", bytes: weightsSize)
        #expect(ModelFiles.complete(in: r, revision: "abc"))
    }

    @Test func noFolderIsNotOnDisk() {
        #expect(!ModelFiles.complete(in: URL(fileURLWithPath: "/nonexistent/models--x")))
    }

    @Test func revisionCheckIgnoresStaleSnapshotsAndPrunesSupersededBlobs() throws {
        let r = try repo() // creates snapshots/abc
        try link(r, "model.safetensors", bytes: 100)
        try linkRequiredSupportFiles(r)
        // Old revision `abc` is complete, but pinned new revision `def` is NOT on disk yet!
        #expect(ModelFiles.complete(in: r, revision: "abc"))
        #expect(!ModelFiles.complete(in: r, revision: "def"))

        // Pruning while `def` is absent must NOT touch `abc`.
        ModelFiles.pruneSupersededSnapshots(in: r, keeping: "def")
        #expect(ModelFiles.complete(in: r, revision: "abc"))

        // Now install new revision `def` referencing a new blob + support files.
        let fm = FileManager.default
        let newSnap = r.appendingPathComponent("snapshots/def")
        try fm.createDirectory(at: newSnap, withIntermediateDirectories: true)
        let newBlob = r.appendingPathComponent("blobs/new-weights-blob")
        try Data(repeating: 2, count: 200).write(to: newBlob)
        try fm.createSymbolicLink(at: newSnap.appendingPathComponent("model.safetensors"), withDestinationURL: newBlob)
        try linkRequiredSupportFiles(r, revision: "def")
        // Leave an active `.incomplete` file to prove pruning skips it safely.
        let activePartial = r.appendingPathComponent("blobs/other.incomplete")
        try Data(repeating: 3, count: 16).write(to: activePartial)

        #expect(ModelFiles.complete(in: r, revision: "def"))
        ModelFiles.pruneSupersededSnapshots(in: r, keeping: "def")

        #expect(!fm.fileExists(atPath: r.appendingPathComponent("snapshots/abc").path))
        #expect(!fm.fileExists(atPath: r.appendingPathComponent("blobs/abc-model.safetensors-blob").path))
        #expect(fm.fileExists(atPath: newBlob.path))
        #expect(fm.fileExists(atPath: activePartial.path))
        #expect(ModelFiles.complete(in: r, revision: "def"))
    }

    /// A file that broke off counts for the room the rest needs, never for a finished model, and
    /// only when it's of the version that's wanted.
    @Test func whatIsHereOfADownloadThatBrokeOff() throws {
        let (hub, repo) = try hubRepo()
        defer { try? FileManager.default.removeItem(at: hub) }
        let weights = String(repeating: "a", count: 64), small = String(repeating: "b", count: 40)
        #expect(ModelFiles.onDisk(in: hub, repoFolderName: "models--test--model", revision: "abc") == nil)
        let list = hub.appendingPathComponent(".metadata/models--test--model")
        try FileManager.default.createDirectory(at: list, withIntermediateDirectories: true)
        try Data("""
        {"entries":[{"path":"model.safetensors","type":"file","size":1000,"oid":"\(small)","lfs":{"oid":"\(weights)","size":1000}},
         {"path":"config.json","type":"file","size":50,"oid":"\(small)"},
         {"path":"README.md","type":"file","size":7000,"oid":"\(small)"}]}
        """.utf8).write(to: list.appendingPathComponent("abc.json"))
        func have() -> Int64? { ModelFiles.onDisk(in: hub, repoFolderName: "models--test--model", revision: "abc")?.have }
        func put(_ path: String, _ bytes: Int) throws { try Data(repeating: 1, count: bytes).write(to: repo.appendingPathComponent(path)) }

        #expect(have() == 0)
        #expect(ModelFiles.onDisk(in: hub, repoFolderName: "models--test--model", revision: "abc")?.total == 1050)
        try put("blobs/\(weights).incomplete", 900)
        try put("blobs/\(String(repeating: "c", count: 64)).incomplete", 800) // another version's
        #expect(have() == 900)
        #expect(!ModelFiles.complete(in: repo, revision: "abc"))
        try put("blobs/\(small)", 50)
        #expect(have() == 950)
        // Whole, linked and still beside its old partial: counted once.
        try put("blobs/\(weights)", 1000)
        try FileManager.default.createSymbolicLink(
            atPath: repo.appendingPathComponent("snapshots/abc/model.safetensors").path, withDestinationPath: "../../blobs/\(weights)")
        #expect(have() == 1050)
    }

    @Test func aFileListCannotNameAPath() {
        let sha = String(repeating: "A", count: 64), git = String(repeating: "1", count: 40)
        #expect(ModelFiles.blobName(oid: git, lfs: sha) == sha.lowercased())
        #expect(ModelFiles.blobName(oid: git, lfs: nil) == git)
        #expect(ModelFiles.blobName(oid: "../../../x", lfs: nil) == nil)
        #expect(ModelFiles.blobName(oid: git, lfs: git) == nil)
        #expect(ModelFiles.blobName(oid: nil, lfs: nil) == nil)
    }
}
