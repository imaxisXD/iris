import Foundation

// What Iris remembers about loading a model on this PC's graphics card, so that a card that takes
// the helper down with it is left alone, and one that works stays in use.
//
// Three small files in the models folder:
// - `loading.breadcrumb` (`LlamaLoadMark`): there while a model is loading. One found by the next
//   load means the helper went away in the middle.
// - `graphics-card-<llama.cpp>-<card>.txt` (`LlamaCardRecord`): only on a PC where a load on that
//   card didn't finish. A new llama.cpp or another card starts afresh, under a name of its own.
// - `gpu-disabled-<llama.cpp>.flag`: Iris up to 0.15.2 wrote it after one unfinished load, for good.
//   It can't say whether the card had crashed or Iris had only been closed, so it counts as one
//   doubt: the card gets one more try, and the file goes.

// MARK: - The load in progress

/// `loading.breadcrumb`. The first four lines are what every Iris since 0.9.0 writes and reads.
public struct LlamaLoadMark: Equatable, Sendable {
    public var model: String
    public var repack: Bool
    public var gpu: Bool
    /// The llama.cpp that was loading; nil in the oldest files.
    public var commit: String?
    /// This load's own name, so it's counted once. Nil from an older Iris.
    public var id: String?
    /// The card it was loading on (`LlamaCardMemory.key`). Nil from an older Iris.
    public var card: String?
    /// The helper crashed during this load: added by the crash itself (`iris_crash_mark.h`).
    /// Without it nobody knows: Iris may have been closed, updated, or the PC shut down.
    public var crashed: Bool
    /// The load itself was over and the card was being prepared (`CardPreparation`), with this many
    /// sessions side by side. `gpu` is false then: Iris up to 0.15.2 would take the mark for a crash.
    public var preparing: Int?
    /// The helper that wrote it, by its process id.
    public var pid: Int?
    /// The add-on (`AddonFile.sha256`) the load had, or the card was being prepared for. Nil without one.
    public var addon: String?

    public init(
        model: String, repack: Bool, gpu: Bool, commit: String? = nil, id: String? = nil,
        card: String? = nil, crashed: Bool = false, preparing: Int? = nil, pid: Int? = nil,
        addon: String? = nil
    ) {
        self.model = model
        self.repack = repack
        self.gpu = gpu
        self.commit = commit
        self.id = id
        self.card = card
        self.crashed = crashed
        self.preparing = preparing
        self.pid = pid
        self.addon = addon
    }

    /// Set by Iris for the helper it starts next, on Windows: the process id of the one before it,
    /// when Windows' exit code says that one crashed (`helper_exit.rs`).
    public static let crashedHelperVariable = "IRIS_LLAMA_CRASHED"

    /// The mark as the next helper should judge it. Some crashes never reach the helper's own crash
    /// mark (`__fastfail`, a corrupted heap); Iris outlives them and can tell. Only the crashed
    /// helper's own mark counts: one that was there before it says nothing about that crash.
    /// `reader` is the helper asking: Windows may give it the crashed one's number, and what it wrote
    /// itself since is no crash.
    public func told(by environment: [String: String], reader: Int) -> LlamaLoadMark {
        guard let pid, pid != reader, let crashed = environment[Self.crashedHelperVariable], Int(crashed) == pid
        else { return self }
        var mark = self
        mark.crashed = true
        return mark
    }

    /// Nil when no load can be read out of it (empty, or cut off before it says much).
    public init?(text: String) {
        let fields = LlamaCardMemory.fields(text)
        guard let model = fields["model"], !model.isEmpty else { return nil }
        self.init(
            model: model, repack: fields["repack"] == "1", gpu: fields["gpu"] == "1",
            commit: fields["commit"], id: fields["id"], card: fields["card"],
            crashed: fields["crashed"] == "1", preparing: fields["preparing"].flatMap { Int($0) },
            pid: fields["pid"].flatMap { Int($0) }, addon: fields["addon"])
    }

    public var text: String {
        var lines = ["model=\(model)", "repack=\(repack ? 1 : 0)", "gpu=\(gpu ? 1 : 0)"]
        if let commit { lines.append("commit=\(commit)") }
        if let id { lines.append("id=\(id)") }
        if let card { lines.append("card=\(card)") }
        if let preparing { lines.append("preparing=\(preparing)") }
        if let pid { lines.append("pid=\(pid)") }
        if let addon { lines.append("addon=\(addon)") }
        if crashed { lines.append("crashed=1") }
        return lines.joined(separator: "\n") + "\n"
    }
}

// MARK: - The rule

/// What is known about one graphics card. No record at all means nothing ever went wrong on it.
///
/// | what happened to a load on the card          | the card                                  |
/// |----------------------------------------------|-------------------------------------------|
/// | the helper crashed                           | off                                       |
/// | it didn't finish, nobody knows why           | stays on; off after two in a row          |
/// | either one, while the card is on trial       | off, for longer than the last time        |
/// | it finished                                  | stays on, and the unfinished ones forgotten |
/// | cut off while the card was being prepared    | stays on: the load had finished           |
/// | a crash then, several sessions side by side  | stays on: the next go is one at a time    |
/// | a crash then, one at a time                  | off                                       |
///
/// Preparing a card can take a minute, and somebody closing Iris in it says nothing about the card.
/// One that keeps ending the helper there without a word isn't prepared any more after three times
/// (`CardPreparation.isNeeded`).
///
/// A crash is one the helper noted itself (`crashed=1`), or one Iris told the next helper about
/// (`LlamaLoadMark.told`).
///
/// Off lasts 1 day, then 7, 30 and 90. Then the card is on trial: one load, and off again if that
/// doesn't finish. So a bad card costs two stops the first time at most, and one after that, which
/// is inside what the app allows (it starts the helper again three times in 10 minutes).
public struct LlamaCardRecord: Equatable, Sendable {
    /// Loads in a row that began and didn't finish, with nothing to say why.
    public var unfinished = 0
    /// How often the card was given up on, which sets how long the next time lasts.
    public var timesOff = 0
    /// When it was given up on (seconds since 1970); nil while it's in use.
    public var offSince: Int64?
    /// The next load decides: its time off is over, or an older Iris had turned it off.
    public var onTrial = false
    /// Loads that finished since it was last given up on.
    public var finished = 0
    /// The last load counted here (`LlamaLoadMark.id`).
    public var counted = ""

    public init() {}

    public static let unfinishedAllowed = 1
    static let day: Int64 = 24 * 60 * 60
    static let daysOff: [Int64] = [1, 7, 30, 90]
    /// This many finished loads and the past is forgotten. Not one: a card that crashes every
    /// third load would then be tried again every day.
    static let finishedToForget = 20
    /// 26 December 2026, when this was written. A clock that says less is wrong (a flat battery).
    static let earliestRealTime: Int64 = 1_798_243_200

    /// It was given up on, and nothing but a few finished loads speaks for it since: it may be prepared
    /// again however many never finished, as often as a new card is (`CardPreparation.Record.onceMore`).
    /// Not on the trial alone: that load is over once Iris is closed in the preparation after it.
    var isProving: Bool { timesOff > 0 && finished < CardPreparation.mostTries }

    var timeOff: Int64 { Self.daysOff[min(max(timesOff, 1), Self.daysOff.count) - 1] * Self.day }

    /// A load on this card that never finished, found by the next one.
    public mutating func count(_ mark: LlamaLoadMark, now: Int64) {
        if let sessions = mark.preparing, !mark.crashed || sessions > 1 { return }
        if let id = mark.id {
            guard id != counted else { return }
            counted = id
        }
        unfinished += 1
        guard mark.crashed || onTrial || unfinished > Self.unfinishedAllowed else { return }
        timesOff += 1
        offSince = now
        onTrial = false
        unfinished = 0
        finished = 0
    }

    /// Whether the load about to start may use the card.
    public mutating func mayUse(oldFlag: Bool, now: Int64) -> Bool {
        if oldFlag && timesOff == 0 {
            timesOff = 1
            onTrial = true
        }
        guard let since = offSince else { return true }
        if now < since {
            // The clock was ahead when the card was given up on: wait from now, or it could take
            // years. A clock that is plainly wrong now says nothing, and is put right later.
            if now >= Self.earliestRealTime { offSince = now }
            return false
        }
        guard now - since >= timeOff else { return false }
        offSince = nil
        onTrial = true
        return true
    }

    /// A load on this card finished, so it works, whatever another start thought meanwhile.
    public mutating func loadFinished() {
        unfinished = 0
        offSince = nil
        onTrial = false
        finished += 1
        if timesOff == 0 || finished >= Self.finishedToForget { self = LlamaCardRecord() }
    }

    // MARK: As a file

    /// Nil for a file that isn't whole: then nothing is known.
    public init?(text: String) {
        let f = LlamaCardMemory.fields(text)
        func count(_ name: String) -> Int? { f[name].flatMap(Int.init).flatMap { (0 ... 100_000).contains($0) ? $0 : nil } }
        guard f["end"] == "1", let unfinished = count("unfinished"), let timesOff = count("timesOff"),
              let finished = count("finished")
        else { return nil }
        self.unfinished = unfinished
        self.timesOff = timesOff
        self.finished = finished
        if let since = f["offSince"] {
            guard let seconds = Int64(since), seconds >= 0 else { return nil }
            offSince = seconds
        }
        onTrial = f["onTrial"] == "1"
        counted = f["counted"] ?? ""
    }

    public var text: String {
        var lines = ["unfinished=\(unfinished)", "timesOff=\(timesOff)", "finished=\(finished)"]
        if let offSince { lines.append("offSince=\(offSince)") }
        if onTrial { lines.append("onTrial=1") }
        if !counted.isEmpty { lines.append("counted=\(counted)") }
        return (lines + ["end=1"]).joined(separator: "\n") + "\n"
    }
}

// MARK: - The files

/// Reads and keeps the records. Whatever can't be read counts as nothing known; whatever can't be
/// written changes nothing, except that a card isn't given another chance nobody could remember.
public struct LlamaCardMemory: Sendable {
    public let folder: URL
    /// The llama.cpp in this Iris (`LlamaPin.commit`).
    public let commit: String

    public init(folder: URL, commit: String) {
        self.folder = folder
        self.commit = commit
    }

    /// A card's short name in file names, from the one its driver gives ("NVIDIA GeForce RTX 4060").
    public static func key(_ description: String) -> String {
        String(IrisSHA256.hex(IrisSHA256.hash(Array(description.utf8))).prefix(8))
    }

    public func file(card: String) -> URL {
        folder.appendingPathComponent("graphics-card-\(commit.prefix(8))-\(card).txt")
    }

    /// What Iris up to 0.15.2 left after one unfinished load.
    public var oldFlag: URL { folder.appendingPathComponent("gpu-disabled-\(commit.prefix(8)).flag") }

    public struct Answer: Equatable, Sendable {
        public let useCard: Bool
        /// The card was given up on and has yet to be prepared since (`LlamaCardRecord.isProving`).
        public let isProving: Bool
        /// Nil when nothing ever went wrong.
        public let news: News?
        /// The card is being found out about: nothing else new belongs in this load.
        public var isTrial: Bool { news == .anotherTry }
        /// For the helper's log.
        public var note: String? { news?.note }
    }

    /// What Iris made of the card, for its log and the app's record.
    public enum News: Equatable, Sendable {
        case leftAlone(days: Int, times: Int)
        case anotherTry
        case didNotFinish

        var note: String {
            switch self {
            case .leftAlone(let days, let times): "leaving the graphics card alone for \(days) day(s) (given up on \(times) time(s))"
            case .anotherTry: "giving the graphics card another try"
            case .didNotFinish: "the last load on the graphics card didn't finish; using it again"
            }
        }
    }

    /// The add-on that what the last load left is held against, and so nothing else (`beforeLoad` isn't
    /// given it then), whichever model comes next. It's the newest thing in a load, so the next one leaves
    /// it out first; the card is only counted for a load that didn't finish without it either.
    /// - A card on trial is loaded on without one (`Answer.isTrial`), so that load is always the card's.
    /// - While the card was being prepared for it, only when the helper crashed: that takes a while, and
    ///   somebody closing Iris in it says nothing.
    public func addonToBlame(_ leftover: LlamaLoadMark?) -> String? {
        guard let leftover, let addon = leftover.addon, leftover.commit ?? commit == commit else { return nil }
        if leftover.preparing != nil { return leftover.crashed ? addon : nil }
        return addon
    }

    /// Before a load: counts one that never finished, then says whether this one may use `card`
    /// (nil: there is none, or it's switched off; what happened last time is still remembered).
    public func beforeLoad(card: String?, leftover: LlamaLoadMark?, now: Date = Date()) -> Answer {
        let now = Int64(max(0, min(now.timeIntervalSince1970, 1e11)))
        var record = card.map(read) ?? LlamaCardRecord()
        var counted = false
        var givenUp: News?
        if let leftover, leftover.gpu || leftover.preparing != nil, leftover.commit ?? commit == commit,
           let its = leftover.card ?? card {
            if its == card {
                let before = record
                record.count(leftover, now: now)
                counted = record != before
            } else {
                let before = read(its)
                var other = before
                other.count(leftover, now: now)
                _ = write(other, card: its)
                if other.timesOff > before.timesOff { givenUp = Self.news(other, useCard: false) }
            }
        }
        // Iris may have switched the card off for this helper already: that it's given up is still news.
        guard let card else { return Answer(useCard: false, isProving: false, news: givenUp) }

        let flagged = FileManager.default.fileExists(atPath: oldFlag.path)
        let before = record
        var useCard = record.mayUse(oldFlag: flagged, now: now)
        // A trial is always written down first: if it can't be, the card stays off.
        if counted || record != before || (useCard && record.onTrial) {
            let kept = write(record, card: card)
            if useCard && record.onTrial && !kept { useCard = false }
        }
        if flagged && record.timesOff > 0 && read(card).timesOff > 0 {
            try? FileManager.default.removeItem(at: oldFlag) // dropped: it only counts once, however long it stays
        }
        return Answer(useCard: useCard, isProving: useCard && record.isProving, news: Self.news(record, useCard: useCard))
    }

    /// After a load on the card that finished. Touches nothing on a PC where nothing went wrong.
    public func loadFinished(card: String) {
        guard FileManager.default.fileExists(atPath: file(card: card).path) else { return }
        var record = read(card)
        record.loadFinished()
        if record == LlamaCardRecord() {
            try? FileManager.default.removeItem(at: file(card: card)) // dropped: the next load that finishes tries again
        } else {
            _ = write(record, card: card)
        }
    }

    public func read(_ card: String) -> LlamaCardRecord {
        // dropped: no file, nothing ever went wrong
        guard let text = try? String(contentsOf: file(card: card), encoding: .utf8) else { return LlamaCardRecord() }
        return LlamaCardRecord(text: text) ?? LlamaCardRecord()
    }

    private func write(_ record: LlamaCardRecord, card: String) -> Bool {
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try Data(record.text.utf8).write(to: file(card: card), options: .atomic)
            return true
        } catch {
            return false
        }
    }

    private static func news(_ record: LlamaCardRecord, useCard: Bool) -> News? {
        if !useCard { return .leftAlone(days: Int(record.timeOff / LlamaCardRecord.day), times: record.timesOff) }
        if record.onTrial { return .anotherTry }
        return record.unfinished > 0 ? .didNotFinish : nil
    }

    /// `name=value` lines, whatever the line ends. The first of a name wins.
    static func fields(_ text: String) -> [String: String] {
        var fields: [String: String] = [:]
        for line in text.split(whereSeparator: \.isNewline) {
            guard let equals = line.firstIndex(of: "=") else { continue }
            let name = String(line[..<equals])
            if fields[name] == nil { fields[name] = String(line[line.index(after: equals)...]) }
        }
        return fields
    }
}
