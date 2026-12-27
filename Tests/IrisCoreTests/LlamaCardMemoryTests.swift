import Foundation
import Testing
@testable import IrisCore

/// A PC as the loads see it: its models folder on a real disk, its clock, and one graphics card.
/// Every start goes the way `LlamaRuntime.start` does: judge, leave a mark, load, take it away.
private final class PC {
    /// `crashedUnnoted`: a crash that never reached the helper's own crash mark. Only Iris saw it.
    enum End { case finished, interrupted, crashed, crashedUnnoted, cancelled }

    let folder: URL
    var now = Date(timeIntervalSince1970: 1_800_000_000)
    var commit = "cd959bae99ff"
    var card: String? = LlamaCardMemory.key("NVIDIA GeForce RTX 4060")
    private var loads = 0
    /// Every start is a helper of its own.
    var helper = 4000
    /// What Iris tells the next helper, and only that one.
    var environment: [String: String] = [:]
    private var isProving = false
    /// What `CardPreparationFile` remembers of the card's driver.
    var prepared = CardPreparation.Record(driver: "one")

    init() {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("iris-card-\(UUID().uuidString)")
        try! FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    deinit { try? FileManager.default.removeItem(at: folder) }

    var memory: LlamaCardMemory { LlamaCardMemory(folder: folder, commit: commit) }
    var breadcrumb: URL { folder.appendingPathComponent("loading.breadcrumb") }
    var record: LlamaCardRecord { memory.read(card!) }
    var files: [String] { (try? FileManager.default.contentsOfDirectory(atPath: folder.path).sorted()) ?? [] }

    func leave(_ text: String) { try! Data(text.utf8).write(to: breadcrumb) }

    /// One load; true if it was on the card. `end` is what happens to a load on the card (one on the
    /// processor always finishes). `switchedOff`: started with IRIS_LLAMA_GPU=off.
    @discardableResult
    func start(_ end: End = .finished, model: String = "fast", switchedOff: Bool = false) -> Bool {
        let used = begin(model: model, switchedOff: switchedOff)
        self.end(used ? end : .finished, onCard: used)
        return used
    }

    func begin(model: String = "fast", switchedOff: Bool = false) -> Bool {
        helper += 4
        let left = (try? String(contentsOf: breadcrumb, encoding: .utf8)).flatMap(LlamaLoadMark.init(text:))
        let answer = memory.beforeLoad(
            card: switchedOff ? nil : card, leftover: left?.told(by: environment, reader: helper), now: now)
        environment = [:]
        loads += 1
        isProving = answer.isProving
        let mark = LlamaLoadMark(
            model: model, repack: false, gpu: answer.useCard, commit: commit,
            id: answer.useCard ? "load\(loads)" : nil, card: answer.useCard ? card : nil, pid: helper)
        try? Data(mark.text.utf8).write(to: breadcrumb, options: .atomic)
        return answer.useCard
    }

    func end(_ end: End, onCard: Bool = true) {
        switch end {
        case .finished:
            if onCard { memory.loadFinished(card: card!) }
            try? FileManager.default.removeItem(at: breadcrumb)
        case .cancelled: try? FileManager.default.removeItem(at: breadcrumb)
        case .interrupted: break
        case .crashed:
            // What `iris_crash_mark.cpp` does: adds a line to the mark that's there.
            let text = (try? String(contentsOf: breadcrumb, encoding: .utf8)) ?? ""
            if !text.isEmpty { leave(text + "crashed=1\n") }
        case .crashedUnnoted: tellNextHelper()
        }
    }

    /// What `helper_exit.rs` does when the helper's exit code is a crash's.
    func tellNextHelper() { environment = [LlamaLoadMark.crashedHelperVariable: "\(helper)"] }

    func wait(days: Double) { now += days * 86400 }

    /// What becomes of a preparation. The last three are what a card does every time.
    enum Preparing { case finishes, cutOff, crashes, crashesUnnoted, crashesSideBySide, endsWithoutAWord }
    enum After: Equatable { case onProcessor, ended, ready(prepared: Bool) }

    /// A start whose load finishes and whose card is then prepared, in the order `LlamaRuntime.start`
    /// and `prepareCard` do it.
    @discardableResult
    func startAndPrepare(_ ends: Preparing, switchedOff: Bool = false) -> After {
        let used = begin(switchedOff: switchedOff)
        end(.finished, onCard: used)
        guard used else { return .onProcessor }
        let noted = isProving ? prepared.onceMore : prepared
        guard CardPreparation.asksDriver(noted, wholeModel: true, firstWordSeconds: 0.5),
              CardPreparation.isNeeded(noted, firstWordSeconds: 0.5)
        else { return .ready(prepared: prepared.finished > 0) }
        let sessions = CardPreparation.atOnce(noted, cores: 8, threads: 8, room: 4)
        prepared = noted.begun
        leave(LlamaLoadMark(
            model: "fast", repack: false, gpu: false, commit: commit, id: "prep\(loads)", card: card,
            preparing: sessions, pid: helper).text)
        switch ends {
        case .cutOff, .endsWithoutAWord: return .ended
        case .crashes: end(.crashed); return .ended
        case .crashesUnnoted: end(.crashedUnnoted); return .ended
        case .crashesSideBySide where sessions > 1: end(.crashed); return .ended
        case .finishes, .crashesSideBySide:
            prepared = noted.done
            try! FileManager.default.removeItem(at: breadcrumb)
            return .ready(prepared: true)
        }
    }
}

@Suite struct LlamaCardMemoryTests {
    @Test func aCardThatWorksLeavesNothingBehind() {
        let pc = PC()
        for _ in 0 ..< 3 { #expect(pc.start()) }
        #expect(pc.files.isEmpty)
    }

    @Test func oneInterruptedLoadKeepsTheCard() {
        let pc = PC()
        #expect(pc.start(.interrupted))
        #expect(pc.start())
        #expect(pc.files.isEmpty, "a finished load forgets it")
        // Now and then for years, it never adds up.
        for _ in 0 ..< 50 {
            #expect(pc.start(.interrupted))
            #expect(pc.start())
        }
    }

    @Test func twoUnfinishedLoadsInARowTurnTheCardOffForADay() {
        let pc = PC()
        #expect(pc.start(.interrupted))
        #expect(pc.start(.interrupted))
        #expect(!pc.start())
        pc.wait(days: 0.9)
        #expect(!pc.start())
        pc.wait(days: 0.2)
        #expect(pc.start())
        #expect(pc.start())
    }

    @Test func oneRealCrashTurnsTheCardOff() {
        let pc = PC()
        #expect(pc.start(.crashed))
        #expect(!pc.start())
        #expect(!pc.start())
    }

    @Test func aCrashCountsWhicheverModelLoadsNext() {
        let pc = PC()
        #expect(pc.start(.crashed, model: "best"))
        #expect(!pc.start(model: "tiny"))
        let other = PC()
        #expect(other.start(.interrupted, model: "best"))
        #expect(other.start(.interrupted, model: "tiny"))
        #expect(!other.start(model: "fast"))
    }

    /// Each try costs one stop, and the tries grow rarer: seven stops in the first year, and one more
    /// at the start when nobody saw that it was a crash.
    @Test(arguments: [PC.End.crashed, .crashedUnnoted, .interrupted])
    fileprivate func aBadCardIsTriedAgainMoreAndMoreRarely(end: PC.End) {
        let pc = PC()
        var stops: [Double] = []
        var inARow = 0
        for start in 0 ..< 365 * 4 {
            pc.now = Date(timeIntervalSince1970: 1_800_000_000 + Double(start) * 6 * 3600)
            inARow = 0
            // The app starts the helper again at once, as often as it stops.
            while pc.start(end) {
                stops.append(Double(start) / 4)
                inARow += 1
                #expect(inARow <= (stops.count <= 2 && end == .interrupted ? 2 : 1))
                if inARow > 3 { return }
            }
        }
        #expect(stops == (end == .interrupted ? [0, 0] : [0]) + [1, 8, 38, 128, 218, 308])
    }

    // MARK: A crash only Iris saw (`helper_exit.rs`)

    /// `__fastfail` or a corrupted heap in the middle of a load: the mark has no word of it.
    @Test func aCrashOnlyIrisSawTurnsTheCardOff() {
        let pc = PC()
        #expect(pc.start(.crashedUnnoted))
        #expect(!pc.start())
        // Also when the helper that hears of it was started without the card.
        let switchedOff = PC()
        #expect(switchedOff.start(.crashedUnnoted))
        #expect(!switchedOff.start(switchedOff: true))
        #expect(!switchedOff.start())
    }

    /// The first helper was closed in the middle of a load; the second crashed before it loaded
    /// anything. The mark that's there is the first one's, so nobody knows what happened to it.
    @Test func aCrashIsNotPutOnAnEarlierHelpersMark() {
        let pc = PC()
        #expect(pc.start(.interrupted))
        pc.environment = [LlamaLoadMark.crashedHelperVariable: "\(pc.helper + 1)"]
        #expect(pc.start())
        #expect(pc.files.isEmpty)
        // An older Iris' mark doesn't say whose it is.
        pc.leave("model=fast\nrepack=0\ngpu=1\ncommit=cd959bae99ff\n")
        pc.tellNextHelper()
        #expect(pc.start())
        // A crash with no load going on.
        pc.tellNextHelper()
        #expect(pc.start())
        #expect(pc.files.isEmpty)
    }

    /// Windows gives numbers out again: the new helper has the crashed one's. The marks it finds
    /// later are its own.
    @Test func aHelperWithTheCrashedOnesNumberIsNotTakenForIt() {
        let own = LlamaLoadMark(model: "fast", repack: false, gpu: true, id: "a", card: "b", pid: 4120)
        let environment = [LlamaLoadMark.crashedHelperVariable: "4120"]
        #expect(own.told(by: environment, reader: 5000).crashed)
        #expect(own.told(by: environment, reader: 4120) == own)
        for other in [[:], [LlamaLoadMark.crashedHelperVariable: ""], [LlamaLoadMark.crashedHelperVariable: "1"]] {
            #expect(own.told(by: other, reader: 5000) == own)
        }
    }

    /// As with a crash the helper noted: several at once isn't held against the card, one at a time is.
    @Test func aCrashOnlyIrisSawWhileTheCardIsPrepared() {
        let pc = PC()
        #expect(pc.startAndPrepare(.crashesUnnoted) == .ended)
        #expect(pc.startAndPrepare(.crashesUnnoted) == .ended, "one more go, one at a time")
        #expect(pc.startAndPrepare(.crashesUnnoted) == .onProcessor)
        #expect(pc.record.timesOff == 1)
    }

    @Test func aCardThatCrashesNowAndThenIsLeftAloneLongerEachTime() {
        let pc = PC()
        var stops = 0
        for load in 0 ..< 4 * 90 {   // four loads a day for three months, every third on the card crashes
            pc.now = Date(timeIntervalSince1970: 1_800_000_000 + Double(load) * 6 * 3600)
            let onCard = pc.begin()
            let crash = onCard && load % 3 == 2
            pc.end(crash ? .crashed : .finished, onCard: onCard)
            if crash { stops += 1 }
        }
        #expect(stops <= 5, "\(stops) stops in three months")
    }

    @Test func aGoodCardIsForgottenAfterTwentyLoads() {
        let pc = PC()
        pc.start(.crashed); pc.start(); pc.wait(days: 1)
        for _ in 0 ..< 19 { #expect(pc.start()) }
        #expect(pc.record.timesOff == 1)
        #expect(pc.start())
        #expect(pc.files.isEmpty)
    }

    /// A load that was called off, or failed with an error and went on with the processor, says
    /// nothing about crashing: it neither counts nor wipes the count.
    @Test func aLoadCalledOffChangesNothing() {
        let pc = PC()
        #expect(pc.start(.interrupted))
        #expect(pc.start(.cancelled))
        #expect(pc.start(.interrupted))
        #expect(!pc.start())
    }

    // MARK: What an older Iris left

    @Test func anOldFlagGetsOneMoreTry() {
        let pc = PC()
        try! Data("commit=cd959bae99ff\n".utf8).write(to: pc.memory.oldFlag)
        #expect(pc.start())
        #expect(!FileManager.default.fileExists(atPath: pc.memory.oldFlag.path))
        #expect(pc.start(.interrupted))
        #expect(pc.start(), "it works: an interruption is an interruption again")
    }

    @Test(arguments: [true, false]) func anOldFlagOnABadCardCostsOneStop(crashLeavesAMark: Bool) {
        let pc = PC()
        try! Data("commit=cd959bae99ff\n".utf8).write(to: pc.memory.oldFlag)
        #expect(pc.start(crashLeavesAMark ? .crashed : .interrupted))
        #expect(!pc.start())
        pc.wait(days: 6.9)
        #expect(!pc.start())
        pc.wait(days: 0.2)
        #expect(pc.start())
    }

    /// The update itself ends the old Iris in the middle of a load.
    @Test func anOldMarkIsReadAsAnInterruption() {
        let pc = PC()
        pc.leave("model=fast\nrepack=0\ngpu=1\ncommit=cd959bae99ff\n")
        #expect(pc.start())
        #expect(pc.files.isEmpty)
        // Without the commit line, from the first Iris that used the card.
        pc.leave("model=fast\nrepack=0\ngpu=1\n")
        #expect(pc.start(.interrupted))
        #expect(!pc.start())
    }

    @Test func anOlderIrisReadsTheNewMark() {
        let mark = LlamaLoadMark(
            model: "fast", repack: false, gpu: true, commit: "cd959bae99ff", id: "a", card: "b", pid: 4120)
        let lines = mark.text.split(separator: "\n").map(String.init)
        #expect(Array(lines.prefix(4)) == ["model=fast", "repack=0", "gpu=1", "commit=cd959bae99ff"])
        #expect(LlamaLoadMark(text: mark.text) == mark)
        #expect(LlamaLoadMark(text: mark.text + "crashed=1\n")?.crashed == true)
    }

    // MARK: The card being prepared, up to a minute after the load (`CardPreparation`)

    @Test func closingIrisWhileTheCardIsPreparedKeepsTheCard() {
        for times in 1 ... 2 {
            let pc = PC()
            for _ in 0 ..< times { #expect(pc.startAndPrepare(.cutOff) == .ended) }
            #expect(pc.startAndPrepare(.finishes) == .ready(prepared: true))
            #expect(pc.files.isEmpty, "nothing is held against it")
        }
        // Every time: it's left unprepared after three, and stays in use.
        let pc = PC()
        for _ in 0 ..< 3 { #expect(pc.startAndPrepare(.cutOff) == .ended) }
        for _ in 0 ..< 5 { #expect(pc.startAndPrepare(.cutOff) == .ready(prepared: false)) }
        #expect(pc.files.isEmpty)
    }

    /// The first start after updating: the old flag's one try, and a preparation as well.
    @Test func anOldFlagAndAPreparationCutOffKeepTheCard() {
        let pc = PC()
        try! Data().write(to: pc.memory.oldFlag)
        #expect(pc.startAndPrepare(.cutOff) == .ended)
        #expect(pc.startAndPrepare(.cutOff) == .ended)
        #expect(pc.startAndPrepare(.finishes) == .ready(prepared: true))
    }

    /// A load cut off, then a preparation, then a load: a load did finish in between.
    @Test func aPreparationCutOffIsNotOneOfTwoInARow() {
        let pc = PC()
        #expect(pc.start(.interrupted))
        #expect(pc.startAndPrepare(.cutOff) == .ended)
        #expect(pc.start(.interrupted))
        #expect(pc.startAndPrepare(.finishes) == .ready(prepared: true))

        // The same when the preparation was the kind that counts if it crashes, one at a time.
        let other = PC()
        for _ in 0 ..< 2 { #expect(other.startAndPrepare(.cutOff) == .ended) }
        #expect(other.start(.interrupted))
        #expect(other.startAndPrepare(.finishes) == .ready(prepared: true))
    }

    @Test func aCardThatCrashesWhileItIsPreparedIsTurnedOff() {
        let pc = PC()
        #expect(pc.startAndPrepare(.crashes) == .ended)
        #expect(pc.startAndPrepare(.crashes) == .ended, "one more go, one at a time")
        #expect(pc.startAndPrepare(.crashes) == .onProcessor)
        #expect(pc.record.timesOff == 1)
        // A year of four starts a day: tried again ever more rarely, and never in use unproven.
        var stops = 2, inARow = 0, most = 0
        for _ in 0 ..< 365 * 4 {
            pc.wait(days: 0.25)
            switch pc.startAndPrepare(.crashes) {
            case .ended: stops += 1; inARow += 1; most = max(most, inARow)
            case .onProcessor: inARow = 0
            case .ready: Issue.record("on the card, which crashes at work it was never asked for"); return
            }
        }
        #expect(stops == 8, "\(stops) stops in a year")
        #expect(most == 1)
    }

    /// Closing Iris in the trial's preparation says nothing about the card, so the trial isn't over: it's
    /// prepared again, as often as a new card is. Then it's left alone, as a new one is.
    @Test func aTrialCutOffWhileTheCardIsPreparedIsNotPassed() {
        func givenUpOn() -> PC {
            let pc = PC()
            for _ in 0 ..< 2 { #expect(pc.startAndPrepare(.crashes) == .ended) }
            #expect(pc.startAndPrepare(.crashes) == .onProcessor)
            pc.wait(days: 1)
            return pc
        }
        for times in 1 ... 2 {
            let bad = givenUpOn()
            for _ in 0 ..< times { #expect(bad.startAndPrepare(.cutOff) == .ended) }
            #expect(bad.startAndPrepare(.crashes) == .ended, "prepared, not in use as it is")
            #expect(bad.startAndPrepare(.crashes) == .onProcessor)
            #expect(bad.record.timesOff == 2)

            let good = givenUpOn()
            for _ in 0 ..< times { #expect(good.startAndPrepare(.cutOff) == .ended) }
            #expect(good.startAndPrepare(.finishes) == .ready(prepared: true))
        }
        let silent = givenUpOn()
        var stops = 0
        while silent.startAndPrepare(.endsWithoutAWord) == .ended, stops < 50 { stops += 1 }
        #expect(stops == 3, "inside what the app allows")
    }

    /// Side by side is what some drivers may not take: it's in use from its second start on.
    @Test func aCardThatOnlyTakesOneAtATimeStaysInUse() {
        let pc = PC()
        #expect(pc.startAndPrepare(.crashesSideBySide) == .ended)
        #expect(pc.startAndPrepare(.crashesSideBySide) == .ready(prepared: true))
        #expect(pc.files.isEmpty)
    }

    /// An ending nobody can tell from Iris being closed: three of them, and it isn't prepared again.
    @Test func aCardThatEndsWithoutAWordThereCostsThreeStops() {
        let pc = PC()
        var stops = 0
        while pc.startAndPrepare(.endsWithoutAWord) == .ended, stops < 50 { stops += 1 }
        #expect(stops == 3)
    }

    @Test func anOldFlagOnACardThatCrashesWhileItIsPrepared() {
        let pc = PC()
        try! Data().write(to: pc.memory.oldFlag)
        var stops = 0
        while pc.startAndPrepare(.crashes) == .ended, stops < 50 { stops += 1 }
        #expect(stops == 2)
        #expect(pc.record.timesOff == 2, "off for a week")
    }

    /// After two stops the app starts the helper without the card, which finds the second one's mark.
    @Test func aCrashWhilePreparingIsRememberedByAStartWithoutTheCard() {
        let pc = PC()
        pc.startAndPrepare(.crashes)
        pc.startAndPrepare(.crashes)
        #expect(pc.startAndPrepare(.crashes, switchedOff: true) == .onProcessor)
        #expect(pc.startAndPrepare(.crashes) == .onProcessor)
        #expect(pc.record.timesOff == 1)
    }

    /// Up to 0.15.2 a mark with gpu=1 turns the card off for good. Going back to one is harmless.
    @Test func anOlderIrisDoesNotTakeAPreparationForALoad() {
        let mark = LlamaLoadMark(
            model: "fast", repack: false, gpu: false, commit: "cd959bae99ff", id: "a", card: "b", crashed: true, preparing: 3)
        #expect(mark.text.contains("gpu=0\n"))
        #expect(LlamaLoadMark(text: mark.text) == mark)
    }

    // MARK: A new llama.cpp, another card

    @Test func aNewLlamaOrAnotherCardStartsAfresh() {
        let pc = PC()
        pc.start(.crashed)
        #expect(!pc.start())
        let first = pc.card
        pc.card = LlamaCardMemory.key("AMD Radeon RX 7600")
        #expect(pc.start())
        #expect(pc.start(.interrupted))
        pc.card = first
        #expect(!pc.start(), "going back and forth doesn't try the bad one again")
        pc.card = LlamaCardMemory.key("AMD Radeon RX 7600")
        #expect(pc.record.unfinished == 1, "and the other card's unfinished load is still its own")
        pc.card = first
        pc.commit = "ffff0000ffff"
        #expect(pc.start())
    }

    @Test func aMarkFromAnotherLlamaIsNotCounted() {
        let pc = PC()
        pc.leave("model=fast\nrepack=0\ngpu=1\ncommit=00000000\ncrashed=1\n")
        #expect(pc.start())
        #expect(pc.files.isEmpty)
    }

    // MARK: The card switched off for one start

    /// After two stops the app may start the helper with IRIS_LLAMA_GPU=off: that start remembers
    /// what it finds, and its own finished load says nothing about the card.
    @Test func aStartWithTheCardSwitchedOffStillRemembers() {
        let pc = PC()
        #expect(pc.start(.interrupted))
        #expect(pc.start(.interrupted))
        #expect(!pc.start(switchedOff: true))
        #expect(!pc.start())

        let flagged = PC()
        try! Data().write(to: flagged.memory.oldFlag)
        #expect(!flagged.start(switchedOff: true))
        #expect(FileManager.default.fileExists(atPath: flagged.memory.oldFlag.path), "its one try isn't used up")
        #expect(flagged.start())
    }

    // MARK: The clock

    @Test func aClockSetBackDoesNotKeepTheCardOffForYears() {
        let pc = PC()
        let real = pc.now
        pc.now = real + 5 * 365 * 86400   // five years ahead when it was given up on
        pc.start(.crashed)
        #expect(!pc.start())
        pc.now = real
        #expect(!pc.start())
        pc.wait(days: 1.1)
        #expect(pc.start())
    }

    @Test func aFlatBatteryDoesNotTryABadCardAtEveryStart() {
        let pc = PC()
        var stops = 0
        for day in 0 ..< 60 {
            let real = Date(timeIntervalSince1970: 1_800_000_000 + Double(day) * 86400)
            for clock in [Date(timeIntervalSince1970: 1_420_070_400), real] {   // 2015 until it's put right
                pc.now = clock
                while pc.start(.crashed) { stops += 1 }
            }
        }
        #expect(stops <= 5, "\(stops) stops in 60 days")
    }

    // MARK: Files that can't be read or written

    @Test(arguments: ["", "mod", "model=\n", "gpu=1\n", "\u{0}\u{0}\u{0}", "model=fast\nrepack=0\ng"])
    func aHalfWrittenMarkIsNotCounted(text: String) {
        let pc = PC()
        pc.leave(text)
        #expect(pc.start())
        #expect(pc.files.isEmpty)
    }

    @Test(arguments: ["", "unfinished=1\ntimesOff=", "unfinished=-4\ntimesOff=1\nfinished=0\nend=1\n",
                      "unfinished=0\ntimesOff=3\nfinished=0\noffSince=1800000000\n", "\u{0}\u{0}"])
    func aHalfWrittenRecordMeansNothingIsKnown(text: String) {
        let pc = PC()
        try! Data(text.utf8).write(to: pc.memory.file(card: pc.card!))
        #expect(pc.start(.crashed))
        #expect(!pc.start(), "and it's written afresh")
    }

    @Test func aRecordComesBackAsItWasWritten() {
        var r = LlamaCardRecord()
        r.unfinished = 1; r.timesOff = 2; r.offSince = 1_800_000_123; r.onTrial = true; r.finished = 7; r.counted = "ab12"
        #expect(LlamaCardRecord(text: r.text) == r)
        #expect(LlamaCardRecord(text: r.text.replacingOccurrences(of: "\n", with: "\r\n")) == r)
        #expect(LlamaCardRecord(text: LlamaCardRecord().text) == LlamaCardRecord())
    }

    /// A folder standing where the record goes: every write of it fails, on every system.
    @Test func withNowhereToWriteABadCardGetsNoSecondChance() throws {
        let pc = PC()
        try FileManager.default.createDirectory(
            at: pc.memory.file(card: pc.card!).appendingPathComponent("in the way"), withIntermediateDirectories: true)
        #expect(pc.start(), "nothing went wrong: the card is used, as before")
        #expect(pc.start(.interrupted))
        #expect(pc.start(), "one interruption")
        #expect(pc.start(.crashed))
        #expect(!pc.start(), "a crash it can see still counts for this start")

        let flagged = PC()
        try FileManager.default.createDirectory(
            at: flagged.memory.file(card: flagged.card!).appendingPathComponent("in the way"), withIntermediateDirectories: true)
        try Data().write(to: flagged.memory.oldFlag)
        #expect(!flagged.start())
        #expect(!flagged.start())
        #expect(FileManager.default.fileExists(atPath: flagged.memory.oldFlag.path), "the old answer holds")
    }

    // MARK: Two helpers at once

    @Test func aSecondHelperDuringALoadDoesNotTurnTheCardOff() {
        let pc = PC()
        #expect(pc.begin())       // the first is loading…
        #expect(pc.start())       // …while a second starts, sees its mark, and finishes
        pc.end(.finished)
        #expect(pc.start())
        #expect(pc.files.isEmpty)
    }

    @Test func aSecondHelperDuringATrialIsPutRightWhenTheFirstFinishes() {
        let pc = PC()
        pc.start(.crashed); pc.start(); pc.wait(days: 1)
        #expect(pc.begin())
        #expect(!pc.start(), "for all it knows the first one is gone")
        pc.end(.finished)
        #expect(pc.start())
    }

    @Test func aLoadIsCountedOnce() {
        let pc = PC()
        #expect(pc.start(.interrupted))
        let mark = try! String(contentsOf: pc.breadcrumb, encoding: .utf8)
        #expect(pc.start(.cancelled))
        pc.leave(mark)            // ended after it was counted and before its mark was replaced
        #expect(pc.start())
    }
}

/// The rule up to 0.15.2, kept to show that these tests tell the two apart: one unfinished load of
/// the same model writes a flag, and the flag is never removed.
@Suite struct LlamaCardOldRuleTests {
    @Test func theOldRuleLostTheCardForGood() {
        let pc = PC()
        var flag = false
        func oldStart(_ left: LlamaLoadMark?) -> Bool {
            if let left, left.model == "fast", left.gpu, left.commit ?? pc.commit == pc.commit { flag = true }
            return !flag
        }
        let mark = LlamaLoadMark(model: "fast", repack: false, gpu: true, commit: pc.commit)
        #expect(oldStart(nil))
        #expect(!oldStart(mark))
        for _ in 0 ..< 100 { #expect(!oldStart(nil)) }
        // The same evening with today's Iris: interrupted once, then used as always.
        pc.leave(mark.text)
        #expect(pc.start())
    }

    // MARK: With an add-on in the load (`FixAddon`)

    /// One load that went wrong is held against one thing: the add-on, or the card, never both.
    @Test func aLoadWithAnAddonIsHeldAgainstTheAddonAndNotTheCard() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("iris-addon-blame-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let memory = LlamaCardMemory(folder: folder, commit: "aaaa1111bbbb")
        func mark(gpu: Bool = true, crashed: Bool = false, preparing: Int? = nil, commit: String? = "aaaa1111bbbb", addon: String? = "add") -> LlamaLoadMark {
            LlamaLoadMark(model: "fast", repack: false, gpu: gpu, commit: commit, id: UUID().uuidString, card: "card", crashed: crashed,
                          preparing: preparing, pid: 7, addon: addon)
        }
        #expect(memory.addonToBlame(nil) == nil && memory.addonToBlame(mark(addon: nil)) == nil)
        for crashed in [false, true] {
            #expect(memory.addonToBlame(mark(crashed: crashed)) == "add")
            #expect(memory.addonToBlame(mark(gpu: false, crashed: crashed)) == "add", "on the processor")
        }
        #expect(memory.addonToBlame(mark(commit: "cccc2222dddd")) == nil, "another llama.cpp")
        // While the card is prepared for it, closing Iris says nothing. A crash does.
        #expect(memory.addonToBlame(mark(gpu: false, preparing: 1)) == nil)
        #expect(memory.addonToBlame(mark(gpu: false, crashed: true, preparing: 1)) == "add")
        #expect(memory.addonToBlame(mark(gpu: false, crashed: true, preparing: 1, addon: nil)) == nil, "the card's own programs")
        // Iris saw it crash where the helper couldn't say so itself.
        let told = mark(gpu: false, preparing: 1).told(by: [LlamaLoadMark.crashedHelperVariable: "7"], reader: 8)
        #expect(memory.addonToBlame(told) == "add")
        // It survives the file it's kept in, and older Irises' files have none.
        #expect(LlamaLoadMark(text: mark().text)?.addon == "add")
        #expect(LlamaLoadMark(text: "model=fast\nrepack=0\ngpu=1\n")?.addon == nil)
    }

    /// A card on trial is loaded on without an add-on: whatever happens then is the card's, and the add-on is
    /// held to account for the load after.
    @Test func onTrialTheCardIsAlone() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("iris-addon-trial-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let memory = LlamaCardMemory(folder: folder, commit: "aaaa1111bbbb")
        func mark(_ id: String, addon: String?) -> LlamaLoadMark {
            LlamaLoadMark(model: "fast", repack: false, gpu: true, commit: "aaaa1111bbbb", id: id, card: "card", crashed: true, addon: addon)
        }
        let start = Date(timeIntervalSince1970: Double(LlamaCardRecord.earliestRealTime) + 1000)
        let off = memory.beforeLoad(card: "card", leftover: mark("1", addon: nil), now: start)
        #expect(!off.useCard && !off.isTrial)
        let later = memory.beforeLoad(card: "card", leftover: nil, now: start.addingTimeInterval(90_000))
        #expect(later.useCard && later.isTrial)
        memory.loadFinished(card: "card")
        // The card passed. A bad add-on in the load after never costs it another week.
        #expect(!memory.beforeLoad(card: "card", leftover: nil, now: start.addingTimeInterval(90_050)).isTrial)
        #expect(memory.addonToBlame(mark("2", addon: "add")) == "add")
    }

    /// After two stops Iris starts the helper with the card switched off. That's when the card is given up,
    /// and it's said then, once.
    @Test func givingUpACardIsSaidWithTheCardSwitchedOff() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("iris-card-off-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let memory = LlamaCardMemory(folder: folder, commit: "aaaa1111bbbb")
        func mark(_ id: String) -> LlamaLoadMark {
            LlamaLoadMark(model: "fast", repack: false, gpu: true, commit: "aaaa1111bbbb", id: id, card: "card")
        }
        #expect(memory.beforeLoad(card: "card", leftover: mark("1")).news == .didNotFinish)
        let answer = memory.beforeLoad(card: nil, leftover: mark("2"))
        #expect(!answer.useCard && answer.news == .leftAlone(days: 1, times: 1))
        #expect(memory.beforeLoad(card: nil, leftover: mark("2")).news == nil, "counted already")
        #expect(memory.beforeLoad(card: nil, leftover: nil).news == nil)
    }
}
