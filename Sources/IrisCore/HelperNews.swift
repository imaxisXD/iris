import Foundation

/// What the helper did by itself and shows nobody, for the app's record of what Iris did
/// (`gpui/src/record.rs`): one of a fixed list of words, which model, and why (`FailureReason`).
/// Never a file's name, a folder or an error's own text.
public enum HelperNews {
    /// A model's add-on (`FixAddon`): people only ever see that Fix works, with it or without.
    /// The app knows these by name (`AddonWhat::from_code`).
    public enum Addon: String, CaseIterable, Sendable {
        /// Its download began, ended, or broke off.
        case coming, here, notHere
        /// What came isn't the file Iris was tested with. It goes, and is fetched once more.
        case damaged
        /// This load does without it, because the last one with it never finished.
        case leftOut
        /// That, or a wrong file, happened too often: it isn't tried any more.
        case givenUp
        /// It was there and couldn't be read or added.
        case refused
        /// The model has it.
        case inUse
    }

    private static let lock = NSLock()
    /// The last thing said of the card. It's the same at every load until something happens.
    nonisolated(unsafe) private static var lastOfCard: LlamaCardMemory.News?
    nonisolated(unsafe) private static var listener: (@Sendable ([String: Any]) -> Void)?
    /// The models whose add-on this helper has said is given up. That stays so, and a model is loaded many
    /// times a day.
    nonisolated(unsafe) private static var givenUp: Set<String> = []

    /// `listener` gets every one from now on, as a line for the app.
    public static func listen(_ listener: @escaping @Sendable ([String: Any]) -> Void) {
        lock.withLock { self.listener = listener }
    }

    /// `why`: the error, when there was one. One that says nobody wanted it any more isn't told.
    public static func addon(_ what: Addon, model: String, why: Error? = nil) {
        if why is CancellationError { return }
        if what == .givenUp, !lock.withLock({ givenUp.insert(model).inserted }) { return }
        say(["event": "addon", "what": what.rawValue, "model": model].merging(why.map { FailureReason($0).fields } ?? [:]) { a, _ in a })
    }

    /// The graphics card, when something went wrong on it before (Windows).
    public static func card(_ news: LlamaCardMemory.News) {
        let isNew = lock.withLock {
            defer { lastOfCard = news }
            return lastOfCard != news
        }
        guard isNew else { return }
        switch news {
        case .leftAlone(let days, let times): say(["event": "card", "what": "leftAlone", "days": days, "times": times])
        case .anotherTry: say(["event": "card", "what": "anotherTry"])
        case .didNotFinish: say(["event": "card", "what": "didNotFinish"])
        }
    }

    static func say(_ line: [String: Any]) { lock.withLock { listener }?(line) }
}
