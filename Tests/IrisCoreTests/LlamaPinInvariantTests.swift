import Foundation
import Testing
@testable import IrisCore

/// scripts/llama/PIN is the one source of truth for the llama.cpp Iris builds against: the Mac's
/// stripped build, Windows' DLLs and the headers the shim compiles with. These hold it to what is
/// actually in the repository, so a header copied from another commit, or a DLL list that drifts,
/// fails here rather than as a crash on someone's PC.
@Suite struct LlamaPinInvariantTests {
    static let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    static let headers = root.appendingPathComponent("Sources/CIrisLlama/llama-include")

    /// PIN's key=value lines (comments and blank lines skipped), read as data.
    static func pin() throws -> [String: String] {
        let text = try String(contentsOf: root.appendingPathComponent("scripts/llama/PIN"), encoding: .utf8)
        var values: [String: String] = [:]
        for raw in text.split(whereSeparator: \.isNewline) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.isEmpty || line.hasPrefix("#") { continue }
            guard let eq = line.firstIndex(of: "=") else {
                Issue.record("PIN line without '=': \(line)")
                continue
            }
            let key = String(line[..<eq])
            #expect(values[key] == nil, "PIN sets \(key) twice")
            values[key] = String(line[line.index(after: eq)...])
        }
        return values
    }

    /// PIN's key for a header file: every character other than A-Z a-z 0-9 becomes `_`.
    static func headerKey(_ fileName: String) -> String {
        "HEADER_SHA256_" + String(fileName.map { $0.isASCII && ($0.isLetter || $0.isNumber) ? $0 : "_" })
    }

    /// `CardPreparation.shapes` follows how this llama.cpp picks its programs. When the pin moves,
    /// look at `CardPreparation.exactSizes` again, and only then change this. On a real card,
    /// `GGML_VK_PIPELINE_STATS=_` names every program as it's built: none after "ready" is right.
    @Test func pinnedTagAndCommit() throws {
        let pin = try Self.pin()
        #expect(pin["LLAMA_TAG"] == "b12110")
        let commit = try #require(pin["LLAMA_COMMIT"])
        #expect(commit.count == 40)
        #expect(commit.allSatisfy { $0.isHexDigit && !$0.isUppercase })
        // The shim's header names the same pin in its first line.
        let header = try String(
            contentsOf: Self.root.appendingPathComponent("Sources/CIrisLlama/include/iris_llama.h"), encoding: .utf8)
        #expect(header.contains("b12110"))
        #expect(header.contains(String(commit.prefix(12))))
    }

    @Test func everyHeaderMatchesItsPinnedHash() throws {
        let pin = try Self.pin()
        let files = try FileManager.default.contentsOfDirectory(atPath: Self.headers.path).filter { !$0.hasPrefix(".") }
        for file in files.sorted() {
            let key = Self.headerKey(file)
            guard let pinned = pin[key] else {
                Issue.record("\(file) in llama-include has no \(key) in PIN")
                continue
            }
            let bytes = try Data(contentsOf: Self.headers.appendingPathComponent(file))
            #expect(IrisSHA256.hex(IrisSHA256.hash(bytes)) == pinned.lowercased(), "\(file) differs from the pinned commit's")
        }
        // And no pinned hash names a file that isn't there.
        let expectedKeys = Set(files.map(Self.headerKey))
        for key in pin.keys where key.hasPrefix("HEADER_SHA256_") {
            #expect(expectedKeys.contains(key), "PIN has \(key) but llama-include has no such file")
        }
    }

    @Test func theHeadersAreLlamaAndGgmlsPublicOnes() throws {
        let files = Set(try FileManager.default.contentsOfDirectory(atPath: Self.headers.path).filter { !$0.hasPrefix(".") })
        #expect(files == ["llama.h", "ggml.h", "ggml-alloc.h", "ggml-backend.h", "ggml-cpu.h", "ggml-opt.h", "gguf.h", "LICENSE"])
    }

    @Test func windowsRuntimeAllowlistIsExactlyTheNineteenDLLs() throws {
        let pin = try Self.pin()
        let list = try #require(pin["WIN_RUNTIME_ALLOWLIST"]).split(separator: " ").map(String.init)
        #expect(Set(list).count == list.count, "a DLL is listed twice")
        let coreAndGpu: Set = ["llama.dll", "ggml.dll", "ggml-base.dll", "libomp.dll", "ggml-vulkan.dll"]
        let variants: Set = [
            "x64", "sse42", "sandybridge", "ivybridge", "piledriver", "haswell", "skylakex", "cannonlake",
            "cascadelake", "icelake", "cooperlake", "zen4", "alderlake", "sapphirerapids",
        ]
        #expect(Set(list) == coreAndGpu.union(variants.map { "ggml-cpu-\($0).dll" }))
    }

    /// The ARM64 installer's DLLs: the four core ones and the one CPU backend upstream's ARM64
    /// build has. No x64 CPU variant may be named (a DLL of the other architecture beside the
    /// brain stops it from starting), and no Vulkan until it has been measured on a Snapdragon.
    @Test func windowsArm64RuntimeAllowlistIsExactlyTheFiveDLLs() throws {
        let pin = try Self.pin()
        let list = try #require(pin["WIN_RUNTIME_ALLOWLIST_ARM64"]).split(separator: " ").map(String.init)
        #expect(Set(list).count == list.count, "a DLL is listed twice")
        #expect(Set(list) == ["llama.dll", "ggml.dll", "ggml-base.dll", "libomp.dll", "ggml-cpu.dll"])
    }

    @Test func windowsZipsArePinnedByTagAndHash() throws {
        let pin = try Self.pin()
        let tag = try #require(pin["LLAMA_TAG"])
        #expect(pin["WIN_CPU_X64_ZIP"] == "llama-\(tag)-bin-win-cpu-x64.zip")
        let cpuSha = try #require(pin["WIN_CPU_X64_SHA256"])
        #expect(cpuSha.count == 64)
        #expect(cpuSha.allSatisfy { $0.isHexDigit && !$0.isUppercase })
        #expect(pin["WIN_VULKAN_X64_ZIP"] == "llama-\(tag)-bin-win-vulkan-x64.zip")
        let vkSha = try #require(pin["WIN_VULKAN_X64_SHA256"])
        #expect(vkSha.count == 64)
        #expect(vkSha.allSatisfy { $0.isHexDigit && !$0.isUppercase })
        #expect(pin["WIN_VULKAN_ARM64_ZIP"] == "llama-\(tag)-bin-win-vulkan-arm64.zip")
        let armSha = try #require(pin["WIN_VULKAN_ARM64_SHA256"])
        #expect(armSha.count == 64)
        #expect(armSha.allSatisfy { $0.isHexDigit && !$0.isUppercase })
        #expect(armSha != vkSha, "the ARM64 zip is pinned with the x64 zip's hash")
    }
}
