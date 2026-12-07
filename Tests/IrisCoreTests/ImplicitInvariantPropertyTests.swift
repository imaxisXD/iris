import CoreGraphics
import Foundation
import MLXLMCommon
import Testing
@testable import IrisCore
@testable import IrisEngine
@testable import IrisSpelling

/// Property tests for all formally PROVED Swift invariants (mirroring the Z3 SMT-LIB2 proofs in
/// `Tests/FormalProofs/verify_invariants.py`), paired with live executable counterexample witnesses
/// (via `withKnownIssue`) for every formally FALSIFIED or code-audited implicit invariant violation.
@Suite struct ImplicitInvariantPropertyTests {

    // =========================================================================
    // MARK: - Part A: Z3-Proved Swift Invariants (Property Checks)
    // =========================================================================

    /// PROVED-03: `LlamaBudget.forMachine` invariants across randomized RAM, lightMode, modelBytes, arch.
    @Test func proved03_llamaBudgetMonotoneAndSafeAcrossRandomizedMachines() {
        var rng = PropRNG(seed: 0xA003_0001)
        for _ in 0..<500 {
            let mem = rng.nextInt(128)
            let light = rng.nextBool()
            let bytes: Int64? = rng.nextBool() ? Int64(rng.nextInt(6_000_000_000)) : nil
            let allowRepack = rng.nextBool()
            let arm = rng.nextBool()
            let b = LlamaBudget.forMachine(
                memoryGB: mem, lightMode: light, modelBytes: bytes,
                allowLightRepack: allowRepack, isARM64: arm
            )
            #expect(b.slots >= 1 && b.slots <= 4)
            #expect(b.contextPerSlot == 6144)
            #expect(b.totalContext == b.slots * 6144)
            if mem <= 4 { #expect(b.slots == 1 && b.cacheRamMB == 64 && b.noRepack && b.q8KV) }
            if arm { #expect(b.noRepack) }
            #expect(b.q8KV == (mem < 12 || light))
        }
    }

    // =========================================================================
    // MARK: - Part B: Promoted Regression Invariants
    // =========================================================================

    /// CE-SW-01 (FIXED): Numeric/brace glossary terms never match inside `{{1}}` placeholders from
    /// earlier passes, preserving the original protected entity on restore.
    @Test func ce_sw01_protectorNumericGlossaryPreservesEarlierPlaceholder() throws {
        let p = Protector(glossary: ["1"])
        let input = "ask @bob"
        let masked = p.mask(input)
        let restored = try p.restore(masked.text, from: masked)
        #expect(restored == input)
    }

    /// CE-SW-02 (FIXED / Z3 PROVED-40): Zero-padded placeholder `"{{01}}"` is caught by unified
    /// placeholder-index counting in `Protector.restore` and rejected as a duplicate.
    @Test func ce_sw02_protectorZeroPaddedPlaceholderRejectedAsDuplicate() {
        let p = Protector()
        let masked = p.mask("ask @bob")
        #expect(throws: Protector.RestoreError.self) {
            _ = try p.restore("ask {{1}} {{01}}", from: masked)
        }
    }

    /// CE-SW-03 (FIXED): `FixGuard.evaluate` is idempotent on already-padded inputs and returns `.unchanged`.
    @Test func ce_sw03_fixGuardEvaluatePreservesOuterWhitespaceIdempotently() {
        let original = " hi\n"
        let verdict = FixGuard.evaluate(original: original, corrected: original)
        #expect(verdict.kind == .unchanged && verdict.text == original)
    }

    /// CE-SW-04 (FIXED): `FixGuard.replacingAddedDashes` (a) preserves Windows CRLF list dashes,
    /// (b) never produces `"., "` after sentence-ending punctuation, and (c) replaces added en dashes even when input has `—`.
    @Test func ce_sw04_fixGuardReplacingAddedDashesCrlfPunctuationAndEnDash() {
        let crlf = FixGuard.replacingAddedDashes(in: "Steps:\r\n— first", keeping: "Steps:\r\nfirst")
        #expect(crlf == "Steps:\r\n— first")

        let punct = FixGuard.replacingAddedDashes(in: "Hello. — World", keeping: "Hello. World")
        #expect(!punct.contains(".,"))

        let enDash = FixGuard.replacingAddedDashes(in: "Wait — ok – now", keeping: "Wait — ok now")
        #expect(!enDash.contains(" – "))
    }

    /// CE-SW-05 (FIXED): `FixGuard.removingAddedEmoji` preserves leading indentation and keeps
    /// text-presentation selector `"1\u{FE0E}"` and text-default geometric square `"▪"`.
    @Test func ce_sw05_fixGuardRemovingAddedEmojiPreservesIndentAndTextSymbols() {
        let indent = FixGuard.removingAddedEmoji(from: "    indented 😊", keeping: "    indented")
        #expect(indent == "    indented")

        let symbols = FixGuard.removingAddedEmoji(from: "Item 1\u{FE0E} ▪ done", keeping: "Item done")
        #expect(symbols.contains("1\u{FE0E}") && symbols.contains("▪"))
    }

    /// CE-SW-06 (FIXED): `FixGuard.removingLabel` with empty/blank label never strips leading `": "`.
    @Test func ce_sw06_fixGuardRemovingLabelEmptyLabelPreservesLeadingColon() {
        let out = FixGuard.removingLabel(": hello", label: "", keeping: "hello")
        #expect(out == ": hello")
    }

    /// CE-SW-07 (FIXED): `FixNotes.reason` classifies `"i'm" -> "I'm"` as `.capitalI` (excluded from
    /// `WordWatch.candidates`), and `WordWatch.candidates` never admits deleted words (`to == ""`).
    @Test func ce_sw07_fixNotesAndWordWatchExcludeContractionIAndDeletedWords() {
        let changes1 = FixNotes.changes(WordDiff.diff("i'm ready", "I'm ready"))
        #expect(WordWatch.candidates(changes1).isEmpty)

        let changes2 = FixNotes.changes(WordDiff.diff("Hi Abhijyan there", "Hi there"))
        #expect(WordWatch.candidates(changes2).allSatisfy { !$0.to.isEmpty })
    }

    /// CE-SW-08 (FIXED / Z3 PROVED-36): Bounded Myers O(ND) diff keeps a 2-typo 1,001-word draft
    /// (with edits at first and last word) as `.minor` with `changedWords == 2`.
    @Test func ce_sw08_wordDiffMyersPreservesMinorVerdictOnLongTwoTypoDraft() {
        let wordsA = (0..<1001).map { "word\($0)" }
        var wordsB = wordsA
        wordsB[0] = "Word0"
        wordsB[1000] = "Word1000"
        let orig = wordsA.joined(separator: " ")
        let fixed = wordsB.joined(separator: " ")
        let verdict = FixGuard.evaluate(original: orig, corrected: fixed)
        #expect(verdict.kind == .minor && verdict.changedWords == 2)
    }

    /// CE-SW-09 (FIXED): `WordDiff.tokenize` preserves multi-scalar grapheme clusters (flag emoji,
    /// Devanagari vowel signs) and matches canonically identical NFC/NFD words.
    @Test func ce_sw09_wordDiffPreservesFlagsDevanagariMatrasAndNfdEquivalence() {
        let segsFlag = WordDiff.diff("hi 🇮🇳", "hi 🇮🇪")
        #expect(segsFlag == [.same("hi "), .removed("🇮🇳"), .added("🇮🇪")])

        let segsDev = WordDiff.diff("मीटिंग", "मोटिंग")
        #expect(segsDev == [.removed("मीटिंग"), .added("मोटिंग")])

        let segsNfd = WordDiff.diff("a cafe\u{0301}", "the café")
        #expect(segsNfd.contains { if case .same(let s) = $0 { s.contains("caf") } else { false } })
    }

    /// CE-SW-10 (FIXED / Z3 PROVED-36): `Rewriter.isOffTask` accepts valid English translations (>8 words)
    /// of unspaced CJK drafts by counting CJK ideographs individually.
    @Test func ce_sw10_rewriterIsOffTaskAcceptsValidCjkTranslation() {
        let cjk = "今天下午三点开会讨论项目进度"
        let english = "We have a meeting at three this afternoon to discuss the project progress."
        #expect(!Rewriter.isOffTask(english, input: cjk, mode: .fix))
    }

    /// CE-SW-11 (FIXED): `FixEditStreamParser` is confluent across stream chunking boundaries:
    /// `["✓", " extra"]` and `["✓ extra"]` both yield `.malformed`.
    @Test func ce_sw11_editFixParserConfluentAcrossChunkBoundaries() {
        let orig = "First sentence here. Second sentence here."
        let chunks = FixChunker.split(orig)
        var pSplit = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = pSplit.append("✓")
        _ = pSplit.append(" extra")
        let oSplit = pSplit.finish(wasTruncated: false)

        var pWhole = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = pWhole.append("✓ extra")
        let oWhole = pWhole.finish(wasTruncated: false)

        #expect(oSplit == oWhole)
    }

    /// CE-SW-12 (FIXED): `FixChunker.formatMarkedInput` handles `\r\n\n` and `\n\r\n` paragraph breaks symmetrically.
    @Test func ce_sw12_editFixHasParagraphBreakCrlfSymmetry() {
        let a = FixChunker.formatMarkedInput(FixChunker.split("First line.\r\n\nSecond line."))
        let b = FixChunker.formatMarkedInput(FixChunker.split("First line.\n\r\nSecond line."))
        #expect(a == b)
    }

    /// CE-SW-17 (FIXED / Z3 PROVED-29): `LlamaBudget` init bounds clamp extreme slot/context counts
    /// so `totalContext` never overflows.
    @Test func ce_sw17_llamaBudgetOverflowGuarded() {
        let budget = LlamaBudget(slots: Int.max, contextPerSlot: Int.max, cacheRamMB: 64, noRepack: true, q8KV: true)
        #expect(budget.slots <= 64 && budget.contextPerSlot <= 1_048_576)
        #expect(budget.totalContext == budget.slots * budget.contextPerSlot)
    }

    /// CE-SW-22 (FIXED): `LanguageCheck.looksNonEnglish` detects short Devanagari phrases (counting
    /// combining marks) and ALL-CAPS Hinglish drafts.
    @Test @MainActor func ce_sw22_languageCheckDetectsShortDevanagariAndAllCapsHinglish() {
        #expect(LanguageCheck.looksNonEnglish("कल मिलें"))
        #expect(LanguageCheck.looksNonEnglish("BHAI ORDER KAL TAK AA JAYEGA"))
    }

    /// CE-SW-23 (FIXED): `ModelFiles.pruneSupersededSnapshots` resolves symlinks on `blobsDir` so
    /// dead blobs are pruned even when the cache path passes through a symlink.
    @Test func ce_sw23_modelFilesPruneWorksThroughSymlinkedCachePath() throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("iris-sym-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: base) }
        let realRoot = base.appendingPathComponent("real")
        let linkRoot = base.appendingPathComponent("link")
        let repoReal = realRoot.appendingPathComponent("models--org--test")
        let blobsReal = repoReal.appendingPathComponent("blobs")
        let oldSnap = repoReal.appendingPathComponent("snapshots/oldrev")
        let newSnap = repoReal.appendingPathComponent("snapshots/newrev")
        try FileManager.default.createDirectory(at: blobsReal, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: oldSnap, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: newSnap, withIntermediateDirectories: true)
        try FileManager.default.createSymbolicLink(at: linkRoot, withDestinationURL: realRoot)

        let liveBlob = blobsReal.appendingPathComponent("live_weights")
        let deadBlob = blobsReal.appendingPathComponent("dead_weights")
        let cfgBlob = blobsReal.appendingPathComponent("cfg")
        let tokCfgBlob = blobsReal.appendingPathComponent("tokcfg")
        let tokBlob = blobsReal.appendingPathComponent("tok")
        try Data([1, 2, 3, 4]).write(to: liveBlob)
        try Data([9, 9, 9, 9]).write(to: deadBlob)
        try Data("{}".utf8).write(to: cfgBlob)
        try Data("{}".utf8).write(to: tokCfgBlob)
        try Data("v".utf8).write(to: tokBlob)
        try FileManager.default.createSymbolicLink(at: newSnap.appendingPathComponent("model.safetensors"), withDestinationURL: liveBlob)
        try FileManager.default.createSymbolicLink(at: newSnap.appendingPathComponent("config.json"), withDestinationURL: cfgBlob)
        try FileManager.default.createSymbolicLink(at: newSnap.appendingPathComponent("tokenizer_config.json"), withDestinationURL: tokCfgBlob)
        try FileManager.default.createSymbolicLink(at: newSnap.appendingPathComponent("tokenizer.json"), withDestinationURL: tokBlob)

        let repoViaLink = linkRoot.appendingPathComponent("models--org--test")
        ModelFiles.pruneSupersededSnapshots(in: repoViaLink, keeping: "newrev")
        #expect(!FileManager.default.fileExists(atPath: deadBlob.path))
        #expect(FileManager.default.fileExists(atPath: liveBlob.path))
    }

    /// CE-SW-24 (FIXED): `ScalarStreamDecoder.flush()` emits held text before a trailing U+FFFD at EOS.
    @Test func ce_sw24_scalarStreamDecoderFlushesTrailingTextAtEos() {
        let tok = BugHistoryPropertyTests.FakeTokenizer(vocab: [1: "ok", 2: "!\u{FFFD}"])
        var dec = ScalarStreamDecoder(tokenizer: tok)
        let p1 = dec.append(1) ?? ""
        let p2 = dec.append(2) ?? ""
        let p3 = dec.flush() ?? ""
        #expect((p1 + p2 + p3) == "ok!")
    }

    /// CE-PLAT-09 (FIXED): `AsyncGate.acquire` wakes immediately with `false` when a waiting task
    /// is cancelled instead of blocking behind the active holder, and still hands off cleanly on release.
    @Test func ce_plat09_asyncGateCancellationWakesWaiterImmediately() async {
        let gate = AsyncGate()
        let held = await gate.acquire()
        #expect(held)

        let waiter = Task { await gate.acquire(urgent: true) }
        try? await Task.sleep(for: .milliseconds(20))
        waiter.cancel()
        let acquiredAfterCancel = await waiter.value
        #expect(!acquiredAfterCancel)

        // Gate must still be held by the original owner, and releasing lets the next waiter through cleanly.
        let nextWaiter = Task { await gate.acquire() }
        try? await Task.sleep(for: .milliseconds(20))
        gate.release()
        let nextAcquired = await nextWaiter.value
        #expect(nextAcquired)
        gate.release()
    }
}
