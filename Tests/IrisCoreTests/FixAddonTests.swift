import Foundation
import Testing
@testable import IrisCore

@Suite struct FixAddonTests {
    @Test func onlyFixUsesIt() {
        for addon in [FixAddon.fast, .tiny] {
            #expect(addon.isOn(for: .editFix))
            #expect(addon.isOn(for: .fix))
            #expect(!addon.isOn(for: .tone))
        }
        #expect(FixAddon.fast.isOn(for: .translate))
        #expect(!FixAddon.tiny.isOn(for: .translate))
    }

    @Test func onlyFastAndTinyHaveOne() {
        #expect(FixAddon.made(for: "fast") == .fast)
        #expect(FixAddon.made(for: "tiny") == .tiny)
        for id in ["best", "lighter", "", "Fast"] { #expect(FixAddon.made(for: id) == nil) }
        #expect(FixAddon.fast.model == "fast" && FixAddon.tiny.model == "tiny")
    }

    /// The push goes with the add-on in memory: without one it's today's, to the letter.
    @Test func thePushComesWithTheAddonAndOnlyThen() throws {
        for (id, single, multi) in [("fast", Float(2), Float(1)), ("tiny", 3, 1.5)] {
            let plain = ModelCatalog.fixProtocol(for: id)
            #expect(plain.with(loaded: nil) == plain)
            let before = try #require(plain.editConfig)
            let after = try #require(plain.with(loaded: FixAddon.made(for: id)).editConfig)
            #expect(after.deltaSingle == single && after.deltaMulti == multi)
            #expect(after.deltaSingle < before.deltaSingle && after.deltaMulti < before.deltaMulti)
            #expect(after.checkTokenId == before.checkTokenId && after.sectionTokenId == before.sectionTokenId)
            #expect(after.checkAliasTokenIds == before.checkAliasTokenIds)
            #expect(after.sectionAliasTokenIds == before.sectionAliasTokenIds)
        }
        #expect(FixProtocol.plain.with(loaded: .fast) == .plain)
    }

    @Test func aPromptReadWithItNeverSharesAName() {
        let turns = Prompts.fixTurns(for: "x", editFix: true)
        for (translating, editFix) in [(false, true), (true, false), (false, false)] {
            let without = Rewriter.cacheKey(for: turns, mode: .fix, translating: translating, editFix: editFix)
            #expect(FixAddon.named(in: without) == nil && DecodeHints.legacy(cacheKey: without).addon == nil)
            var names = [without]
            for addon in [FixAddon.fast, .tiny] {
                let with = Rewriter.cacheKey(for: turns, mode: .fix, translating: translating, editFix: editFix, addon: addon)
                #expect(FixAddon.named(in: with) == addon, "and it says whose it is: one is no use to the other")
                #expect(GenerationModeKind.inferred(fromCacheKey: with) == GenerationModeKind.inferred(fromCacheKey: without))
                #expect(DecodeHints.legacy(cacheKey: with).addon == addon)
                names.append(with)
            }
            #expect(Set(names).count == 3)
        }
        #expect(FixAddon.named(in: nil) == nil)
    }

    /// Everything the rewriter asks the model for says itself whether the add-on answers it, and the
    /// push in it is the one that goes with that: in a short draft, a long one read in parts, a second
    /// try, a translation and a tone.
    @Test(arguments: ["fast", "tiny"]) func everyRequestSaysWhichWeightsItIsFor(id: String) async throws {
        let addon = try #require(FixAddon.made(for: id)), plain = ModelCatalog.fixProtocol(for: id)
        let one = "She go to school every day.", several = "She go to school. He dont like it. We was late."
        let long = (1 ... 60).map { "This are the line number \($0) of a long text." }.joined(separator: "\n")
        for (loaded, single, multi) in [(nil, plain.editConfig!.deltaSingle, plain.editConfig!.deltaMulti),
                                        (addon, addon.deltaSingle, addon.deltaMulti)] as [(FixAddon?, Float, Float)] {
            for (text, foreign, mode, retry) in [
                (one, false, Mode.fix, false), (several, false, .fix, false), (long, false, .fix, false),
                (several, false, .fix, true), (one, true, .fix, false), (one, false, .professional, false),
            ] {
                let asked = Asked()
                let rewriter = Rewriter(
                    generator: asked, isForeign: { _ in foreign }, fixProtocol: plain.with(loaded: loaded))
                // "Nothing to fix" is no answer for a tone, a translation or a second try: those end in an
                // error, after everything they had to ask.
                do { for try await _ in rewriter.run(text, mode: mode, retry: retry) {} } catch {
                    #expect(foreign || retry || !mode.isFix, "\(error)")
                }
                await rewriter.prewarm(mode: mode)
                #expect(!asked.requests.isEmpty && asked.warmed.count == 1)
                let kind: GenerationModeKind = foreign ? .translate : (mode.isFix ? .editFix : .tone)
                let check = try #require(plain.editConfig?.checkTokenId)
                for (n, request) in asked.requests.enumerated() {
                    #expect(request.hints.modeKind == kind)
                    #expect(request.hints.addon == (loaded?.isOn(for: kind) == true ? loaded : nil))
                    #expect(FixAddon.named(in: request.cacheKey) == request.hints.addon)
                    let push = request.hints.logitBiases.first { $0.0 == check }?.1
                    guard kind == .editFix else {
                        #expect(push == nil, "only Fix is pushed")
                        continue
                    }
                    // A second try may not say "nothing to fix" at all, and neither may one after an answer
                    // that was no good; everything else is pushed.
                    if retry || (n > 0 && push == -100) { #expect(push == -100) } else {
                        #expect(push == -(request.hints.sectionTokenId == nil ? single : multi))
                    }
                }
                if text == long { #expect(asked.requests.count > 2) }
                #expect(FixAddon.named(in: asked.warmed[0]) == (mode.isFix ? loaded : nil))
            }
        }
    }
}

/// An add-on that ends the program while it loads is given up, but not for a computer that was switched
/// off at the wrong moment.
@Suite struct AddonTrialTests {
    private let dir = FileManager.default.temporaryDirectory.appendingPathComponent("iris-trial-\(UUID().uuidString)")

    @Test func twoTriesThatNeverEndedAreEnough() {
        defer { try? FileManager.default.removeItem(at: dir) }
        let note = dir.appendingPathComponent("deeper/x.load")
        func trial() -> AddonTrial { AddonTrial(note: note) }      // each load is a new program
        for _ in 1 ... 3 {
            #expect(trial().begin())
            trial().end()
        }
        #expect(!FileManager.default.fileExists(atPath: note.path), "nothing is left behind once it's in")

        #expect(trial().begin())      // and never gets to its end
        #expect(!trial().begin(), "straight after that: without")
        #expect(trial().begin(), "once may have been anything")
        #expect(!trial().begin())
        for _ in 1 ... 3 { #expect(!trial().begin(), "twice in a row: given up") }

        #expect(AddonTrial(note: dir.appendingPathComponent("deeper/y.load")).begin(), "a newer one is tried")
    }

    @Test func oneGoodLoadWipesTheSlate() {
        defer { try? FileManager.default.removeItem(at: dir) }
        let trial = AddonTrial(note: dir.appendingPathComponent("x.load"))
        for _ in 1 ... 3 {
            #expect(trial.begin())
            #expect(!trial.begin())
            #expect(trial.begin())
            trial.end()
        }
    }

    /// Another file than the one it should be is fetched once more, and not for ever.
    @Test func aWrongFileIsFetchedOnceMore() {
        defer { try? FileManager.default.removeItem(at: dir) }
        let trial = AddonTrial(note: dir.appendingPathComponent("x.load"))
        #expect(!trial.isGivenUp)
        trial.refuse()
        #expect(!trial.isGivenUp && trial.begin(), "the next one is tried")
        trial.end()
        trial.refuse()
        trial.refuse()
        #expect(trial.isGivenUp && !trial.begin())
    }

    /// With nowhere to write it down, the next load wouldn't know: so there's no try.
    @Test func withoutANoteThereIsNoTry() throws {
        defer { try? FileManager.default.removeItem(at: dir) }
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let inTheWay = dir.appendingPathComponent("file")
        try Data("x".utf8).write(to: inTheWay)
        #expect(!AddonTrial(note: inTheWay.appendingPathComponent("x.load")).begin())
    }
}

/// Writes down what it's asked, and answers that there's nothing to fix.
private final class Asked: TextGenerator, @unchecked Sendable {
    private let lock = NSLock()
    private var asked: [GenerationRequest] = [], read: [String] = []
    var requests: [GenerationRequest] { lock.withLock { asked } }
    var warmed: [String] { lock.withLock { read } }

    func ensureReady() async throws {}
    func prewarm(_ turns: [PromptTurn], cacheKey: String) async { lock.withLock { read.append(cacheKey) } }
    func stream(_ request: GenerationRequest) -> AsyncThrowingStream<TextStreamEvent, Error> {
        lock.withLock { asked.append(request) }
        return AsyncThrowingStream { $0.yield(.text("✓")); $0.finish() }
    }
    func stream(
        _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
        logitBiases: [(Int, Float)], sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        AsyncThrowingStream { $0.finish() }
    }
}

/// Whether an add-on's file is the very one Iris was tested with (`AddonFile.isRight`).
@Suite struct AddonFileTests {
    private let dir = FileManager.default.temporaryDirectory.appendingPathComponent("iris-addon-file-\(UUID().uuidString)")

    @Test func oneOfTheSameSizeIsNotEnough() throws {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("x.gguf"), note = dir.appendingPathComponent("notes/x.right")
        // The SHA-256 of "right", as `shasum -a 256` gives it.
        let made = AddonFile(repo: "a/b", revision: nil, name: "x.gguf", bytes: 5,
                             sha256: "27042f4e6eca7d0b2a7ee4026df2ecfa51d3339e6d122aa099118ecd8563bad9", fits: "")
        #expect(throws: (any Error).self, "nothing there to read") { try made.isRight(at: file, note: note) }

        try Data("wrong".utf8).write(to: file)
        #expect(made.isWhole(at: file), "its size alone says nothing")
        #expect(try !made.isRight(at: file, note: note))
        #expect(!FileManager.default.fileExists(atPath: note.path))

        try Data("right".utf8).write(to: file)
        #expect(try made.isRight(at: file, note: note))
        #expect(FileManager.default.fileExists(atPath: note.path))
        // Not read again: the note answers. (Same size, same time, other words: only this test does that.)
        let time = try #require(FileManager.default.attributesOfItem(atPath: file.path)[.modificationDate] as? Date)
        try Data("wrong".utf8).write(to: file)
        try FileManager.default.setAttributes([.modificationDate: time], ofItemAtPath: file.path)
        #expect(try made.isRight(at: file, note: note))
        // Written since: read again.
        try FileManager.default.setAttributes([.modificationDate: time.addingTimeInterval(2)], ofItemAtPath: file.path)
        #expect(try !made.isRight(at: file, note: note))
        // And a note about another add-on is no answer for this one.
        let other = AddonFile(repo: "a/b", revision: nil, name: "x.gguf", bytes: 5, sha256: String(repeating: "0", count: 64), fits: "")
        #expect(try !other.isRight(at: file, note: note))
    }
}
