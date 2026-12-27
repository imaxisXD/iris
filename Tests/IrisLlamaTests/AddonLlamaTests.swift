import CIrisLlama
import Foundation
import Testing
@testable import IrisCore
@testable import IrisLlama

private func temporaryDirectory() -> URL {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("iris-addon-tests-\(UUID().uuidString)")
    try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return url
}

/// The small file that goes with a model on Windows (`LlamaAddon`): which one, and what happens when it
/// isn't there, isn't whole, or is what brought the last load down.
@Suite struct LlamaAddonTests {
    /// Until an add-on is public nothing is fetched and nothing more is promised; and one is only ever
    /// taken for the very model file it was trained on.
    @Test func whatEachModelHas() {
        for model in LlamaModel.allCases {
            guard let made = model.addonFile else {
                #expect(model.addon == nil && model.totalDownloadBytes == model.downloadBytes, "\(model)")
                #expect(model.movedPaths == [model.fileName, model.fileName + ".part"])
                continue
            }
            #expect(FixAddon.made(for: model.rawValue) != nil, "\(model): nobody would know how to push with it")
            #expect(made.fits == model.sha256, "\(model): trained on another file")
            #expect(made.sha256.count == 64 && made.bytes > 1_000_000 && made.name.hasSuffix(".gguf"))
            #expect((made.url == nil) == (made.revision == nil))
            let isPublic = made.revision != nil
            #expect(model.totalDownloadBytes == model.downloadBytes + (isPublic ? made.bytes : 0))
            #expect(model.movedPaths.contains(made.name) == isPublic && model.ownPaths.contains(made.name + ".part") == isPublic)
            if !isPublic { #expect(model.addonURL == nil && model.addon == nil) }
        }
    }

    /// A file is only taken whole. While it's on its way it has another name.
    @Test func onlyAWholeFileCounts() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let made = AddonFile(repo: "a/b", revision: nil, name: "x.gguf", bytes: 5, sha256: "", fits: "")
        let file = dir.appendingPathComponent(made.name)
        #expect(!made.isWhole(at: file))
        try Data("four".utf8).write(to: file)
        #expect(!made.isWhole(at: file))
        try Data("fiver".utf8).write(to: file)
        #expect(made.isWhole(at: file))
        // The Mac keeps a model's files behind links.
        let link = dir.appendingPathComponent("link.gguf")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: file)
        #expect(made.isWhole(at: link))
    }

    /// Loads with it that didn't finish are counted: twice in a row and it's given up.
    @Test func twiceInARowAndItIsGivenUp() {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let crumb = LoadingBreadcrumb(modelsDirectory: dir)
        let sha = String(repeating: "a", count: 64), other = String(repeating: "b", count: 64)
        #expect(!crumb.hasGivenUp(addon: sha))
        crumb.setAddonStrikes(1, sha256: sha)
        #expect(!crumb.hasGivenUp(addon: sha), "once may have been the PC switched off")
        crumb.setAddonStrikes(2, sha256: sha)
        #expect(crumb.hasGivenUp(addon: sha))
        #expect(!crumb.hasGivenUp(addon: other), "a newer one is tried")
        #expect(crumb.addonStrikes(sha256: sha, commit: "another llama.cpp") == 0, "and so is this one, by another llama.cpp")
        // A load with it that finishes in between wipes the slate.
        crumb.setAddonStrikes(0, sha256: sha)
        #expect(crumb.addonStrikes(sha256: sha) == 0)
    }

    /// The real start, with the model, after one that never finished: it goes without the add-on once, and the
    /// graphics card's record isn't touched. (No file to load, so it stops right after deciding.)
    @Test func theNextStartLeavesItOutAndCountsNothingAgainstTheCard() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let crumb = LoadingBreadcrumb(modelsDirectory: dir), memory = LlamaCardMemory(folder: dir, commit: LlamaPin.commit)
        let sha = String(repeating: "a", count: 64)
        let addon = LlamaAddon(file: dir.appendingPathComponent("fix.gguf"), bytes: 1, sha256: sha, rule: .tiny)
        for model in [LlamaModel.tiny, .best] {
            crumb.setAddonStrikes(0, sha256: sha)
            crumb.write(model: "tiny", repack: false, card: "abcd1234", addon: sha)
            _ = try? await LlamaRuntime.start(
                model: model, budget: .forMachine(memoryGB: 16, lightMode: true), file: dir.appendingPathComponent("no model.gguf"),
                modelsDirectory: dir, addon: model == .tiny ? addon : nil)
            #expect(crumb.addonStrikes(sha256: sha) == 1 && crumb.read() == nil, "\(model)")
            #expect(!FileManager.default.fileExists(atPath: memory.file(card: "abcd1234").path), "\(model)")
        }
    }

    /// A load on the card that never finished isn't forgotten because the next one has an add-on: it's counted
    /// first, or still there when the engine can't even start.
    @Test func anAddonNeverHidesWhatTheCardDid() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let crumb = LoadingBreadcrumb(modelsDirectory: dir), memory = LlamaCardMemory(folder: dir, commit: LlamaPin.commit)
        let sha = String(repeating: "a", count: 64)
        crumb.write(model: "tiny", repack: false, card: "abcd1234")
        let left = crumb.read()
        _ = try? await LlamaRuntime.start(
            model: .tiny, budget: .forMachine(memoryGB: 16, lightMode: true), file: dir.appendingPathComponent("no model.gguf"),
            modelsDirectory: dir, addon: LlamaAddon(file: dir.appendingPathComponent("fix.gguf"), bytes: 1, sha256: sha, rule: .tiny))
        #expect(memory.read("abcd1234").unfinished == 1 || (left != nil && crumb.read() == left))
        #expect(crumb.addonStrikes(sha256: sha) == 0)
    }

    /// Once a load goes on without its add-on, what comes after isn't held against that.
    @Test func aDroppedAddonIsOutOfTheNote() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let crumb = LoadingBreadcrumb(modelsDirectory: dir)
        crumb.dropAddon()
        #expect(crumb.read() == nil)
        crumb.write(model: "tiny", repack: false, card: "abcd1234", addon: "add")
        var expected = crumb.read()
        expected?.addon = nil
        crumb.dropAddon()
        #expect(crumb.read() == expected && expected?.card == "abcd1234", "the same load, still on the card")
    }

    /// Whether the note about a load was written is known, and one that couldn't be leaves the last alone.
    @Test func aNoteThatCannotBeWrittenIsKnown() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let sha = String(repeating: "a", count: 64), crumb = LoadingBreadcrumb(modelsDirectory: dir)
        #expect(crumb.write(model: "tiny", repack: true, addon: sha))
        #expect(crumb.read()?.addon == sha)
        crumb.clear()
        try FileManager.default.createDirectory(at: crumb.url.appendingPathComponent("in the way"), withIntermediateDirectories: true)
        #expect(!crumb.write(model: "tiny", repack: true, addon: sha))
    }

    @Test func nothingInItsPlaceIsRefusedNotCrashed() {
        #expect(iris_model_load_addon(nil, "x.gguf") != IRIS_OK)
        #expect(!iris_model_has_addon(nil))
        #expect(iris_session_use_addon(nil, true) != IRIS_OK)
        #expect(!iris_session_uses_addon(nil))
    }

    /// With no model in memory and no add-on here, there's nothing to load to know how to ask.
    @Test func withoutOneFixIsAskedAsBefore() async throws {
        let engine = LlamaEngine()
        for model in LlamaModel.allCases where model.addon == nil {
            await engine.setPreferred(model)
            #expect(try await engine.fixProtocol() == model.fixProtocol)
            #expect(await engine.busyModels.isEmpty)
        }
    }
}

private let testFile = URL(fileURLWithPath: ProcessInfo.processInfo.environment["IRIS_LLAMA_TEST_GGUF"] ?? "")
private let testModel = LlamaModel.allCases.first { $0.fileName == testFile.lastPathComponent && $0.family == .qwen35 }

/// The same through the real llama.cpp and a real Tiny or Fast (IRIS_LLAMA_TEST_GGUF), with an add-on of
/// random numbers: it makes the answers worse, which is all that's needed to tell the two apart.
@Suite(.enabled(if: iris_has_llama() != 0 && testModel != nil), .serialized)
struct LlamaAddonEndToEndTests {
    private static func start(_ dir: URL, addon: URL?) async throws -> LlamaRuntime {
        try await LlamaRuntime.start(
            model: #require(testModel), budget: .forMachine(memoryGB: 16, lightMode: true), file: testFile, modelsDirectory: dir,
            addon: addon.map { LlamaAddon(file: $0, bytes: 1_000_000, sha256: String(repeating: "c", count: 64), rule: .tiny) })
    }

    private static let fix = Prompts.fixTurns(for: "i has a apple and it are red", editFix: true)
    private static let tone = Prompts.toneTurns(
        for: "i has a apple and it are red", mode: Mode(id: "formal", label: "Formal", instruction: "Polished."))

    private static func say(_ runtime: LlamaRuntime, _ turns: [PromptTurn], _ key: String, addon: Bool) async throws -> String {
        try await EndToEndTests.collect(runtime.stream(
            turns: turns, temperature: 0, maxTokens: 16, cacheKey: addon ? key + FixAddon.tiny.mark : key, logitBiases: [],
            sectionTokenId: nil, addon: addon ? .tiny : nil)).0
    }

    /// Fix answers with it and a tone without, as they take turns, and neither ever starts from a prompt
    /// the other's weights read: not the one in memory, and not the one saved on disk.
    @Test func fixAndTonesTakeTurns() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let plain = try await Self.start(dir, addon: nil)
        #expect(plain.addon == nil)
        let fixAlone = try await Self.say(plain, Self.fix, "fix-v2:turns", addon: false)
        let toneAlone = try await Self.say(plain, Self.tone, "formal:turns", addon: false)
        await #expect(throws: CancellationError.self) { try await Self.say(plain, Self.fix, "fix-v2:turns", addon: true) }
        await plain.shutdown()

        let addon = try Self.writeAddon(in: dir)
        var fixWith = ""
        // The second time everything is read back from disk.
        for start in 1 ... 2 {
            let runtime = try await Self.start(dir, addon: addon)
            #expect(runtime.addon?.file == addon)
            // Made for Fast's: this one isn't it.
            await #expect(throws: CancellationError.self) {
                _ = try await EndToEndTests.collect(runtime.stream(
                    turns: Self.fix, temperature: 0, maxTokens: 16, cacheKey: nil, logitBiases: [], sectionTokenId: nil, addon: .fast))
            }
            for turn in 1 ... 2 {
                // Read once, a prompt's fixed part is kept: in memory, and for the next start on disk. An
                // answer that comes out right because nothing is ever reused proves nothing.
                func reused(_ what: String) async throws {
                    guard start > 1 || turn > 1 else { return }
                    let stats = try #require(try await runtime.lastGenerationStats())
                    #expect(stats.prefixTokens > 0 && (stats.prefixTrimmed || stats.prefixSlotHit || stats.snapshotHit),
                            "start \(start), turn \(turn), \(what): read all over again")
                }
                let with = try await Self.say(runtime, Self.fix, "fix-v2:turns", addon: true)
                if fixWith.isEmpty { fixWith = with }
                #expect(with == fixWith, "start \(start), turn \(turn)")
                try await reused("Fix")
                #expect(try await Self.say(runtime, Self.tone, "formal:turns", addon: false) == toneAlone, "start \(start), turn \(turn)")
                try await reused("the tone")
                #expect(try await Self.say(runtime, Self.fix, "fix-v2:turns", addon: false) == fixAlone, "start \(start), turn \(turn)")
                try await reused("Fix without")
            }
            // Read ahead, as the app does while nobody asks for anything.
            await runtime.prewarm(turns: Self.fix, cacheKey: "fix-v2:ahead" + FixAddon.tiny.mark)
            await runtime.prewarm(turns: Self.fix, cacheKey: "fix-v2:ahead")
            #expect(try await Self.say(runtime, Self.fix, "fix-v2:ahead", addon: true) == fixWith)
            #expect(try await Self.say(runtime, Self.fix, "fix-v2:ahead", addon: false) == fixAlone)
            await runtime.shutdown()
        }
        #expect(fixWith != fixAlone, "an add-on that changes nothing proves nothing")
        #expect(!FileManager.default.fileExists(atPath: dir.appendingPathComponent("loading.breadcrumb").path))
    }

    /// A long draft makes the session anew, bigger, in the middle of a check: it's still the add-on's.
    @Test func aLongDraftKeepsIt() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let long = Prompts.fixTurns(
            for: (1 ... 140).map { "She go to the market number \($0) and buy a apple for he brother." }.joined(separator: " "), editFix: true)
        let plain = try await Self.start(dir, addon: nil)
        let alone = try await Self.say(plain, long, "fix-v2:long", addon: false), shortAlone = try await Self.say(plain, Self.fix, "fix-v2:short", addon: false)
        await plain.shutdown()
        let runtime = try await Self.start(dir, addon: Self.writeAddon(in: dir))
        let short = try await Self.say(runtime, Self.fix, "fix-v2:short", addon: true)
        let with = try await Self.say(runtime, long, "fix-v2:long", addon: true)
        let read = try #require(try await runtime.lastGenerationStats()).promptTokens
        #expect(read > LlamaContextPlan.initialDynamicContextTokens, "too short to need a bigger session: \(read)")
        #expect(with != alone && short != shortAlone)
        #expect(try await Self.say(runtime, Self.fix, "fix-v2:short", addon: true) == short)
        #expect(try await Self.say(runtime, Self.fix, "fix-v2:short", addon: false) == shortAlone)
        #expect(try await Self.say(runtime, long, "fix-v2:long", addon: false) == alone)
        await runtime.shutdown()
    }

    /// Cut short, not one at all, for another model, or gone since: the model loads and answers without it.
    @Test func aBadOneOnlyMeansGoingWithout() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let plain = try await Self.start(dir, addon: nil)
        let alone = try await Self.say(plain, Self.fix, "fix-v2:bad", addon: false)
        await plain.shutdown()
        let good = try Data(contentsOf: Self.writeAddon(in: dir))
        let files: [(String, Data?)] = [
            ("cut", good.prefix(good.count / 2)), ("page", Data("<html>sign in</html>".utf8)),
            ("other", try Data(contentsOf: Self.writeAddon(in: dir, wider: true))), ("gone", nil)]
        // Nor is a good one tried where nobody could blame it for a crash (a full disk).
        let full = temporaryDirectory(), inTheWay = LoadingBreadcrumb(modelsDirectory: full).url.appendingPathComponent("in the way")
        defer { try? FileManager.default.removeItem(at: full) }
        try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
        let without = try await Self.start(full, addon: Self.writeAddon(in: dir))
        #expect(without.addon == nil)
        #expect(try await Self.say(without, Self.fix, "fix-v2:bad", addon: false) == alone)
        await without.shutdown()
        for (name, bytes) in files {
            let file = dir.appendingPathComponent("\(name).gguf")
            try bytes?.write(to: file)
            let runtime = try await Self.start(dir, addon: file)
            #expect(runtime.addon == nil, "\(name)")
            #expect(try await Self.say(runtime, Self.fix, "fix-v2:bad", addon: false) == alone, "\(name)")
            await runtime.shutdown()
        }
    }

    /// One layer of a real one's shape, in llama.cpp's own file format. `wider`: for another model.
    private static func writeAddon(in dir: URL, wider: Bool = false) throws -> URL {
        let hidden = (testModel == .tiny ? 1024 : 2048) + (wider ? 64 : 0), ffn = testModel == .tiny ? 3584 : 6144, rank = 8
        var seed: UInt64 = 42
        func numbers(_ count: Int, _ size: Float) -> [Float] {
            (0 ..< count).map { _ in
                seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
                return (Float(seed >> 40) / Float(1 << 24) - 0.5) * size
            }
        }
        var tensors: [(name: String, shape: [Int], values: [Float])] = []
        for layer in 0 ..< 6 {
            tensors.append(("blk.\(layer).ffn_down.weight.lora_a", [ffn, rank], numbers(ffn * rank, 0.6)))
            tensors.append(("blk.\(layer).ffn_down.weight.lora_b", [rank, hidden], numbers(hidden * rank, 0.6)))
        }
        var out = Data("GGUF".utf8)
        func put<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.littleEndian) { out.append(contentsOf: $0) } }
        func put(_ text: String) { put(UInt64(text.utf8.count)); out.append(contentsOf: text.utf8) }
        put(UInt32(3)); put(UInt64(tensors.count)); put(UInt64(4))
        for (key, value) in [("general.type", "adapter"), ("general.architecture", "qwen35"), ("adapter.type", "lora")] {
            put(key); put(UInt32(8)); put(value)
        }
        put("adapter.lora.alpha"); put(UInt32(6)); put(Float(rank).bitPattern)
        var at = 0
        for tensor in tensors {
            put(tensor.name); put(UInt32(2)); put(UInt64(tensor.shape[0])); put(UInt64(tensor.shape[1]))
            put(UInt32(0)); put(UInt64(at))
            at += (tensor.values.count * 4 + 31) / 32 * 32
        }
        func fill() { while out.count % 32 != 0 { out.append(0) } }
        fill()
        for tensor in tensors {
            tensor.values.withUnsafeBytes { out.append(contentsOf: $0) }
            fill()
        }
        let file = dir.appendingPathComponent(wider ? "wider.gguf" : "random.gguf")
        try out.write(to: file)
        return file
    }
}
