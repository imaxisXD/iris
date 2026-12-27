/// What Iris gives back when the Mac runs short of memory.
///
/// Word of it can come while a check is under way, when nothing can be let go of. It's kept until
/// nothing uses the model, and the Mac's latest word counts: short of memory and then fine again
/// before the check ends, and Iris keeps the model ready.
public struct MemoryPressure: Sendable {
    public enum Level: Sendable { case normal, warning, critical }

    public enum Answer: Equatable, Sendable {
        case nothing
        /// Give back what only makes the next check quicker.
        case trim
        /// Give back the model too.
        case letGo
    }

    /// What the Mac said while the model was in use, and nothing has been done about yet.
    public private(set) var waiting: Level = .normal

    public init() {}

    /// The Mac's word just now. `inUse`: a check, a prewarm or a load for one is under way.
    public mutating func heard(_ level: Level, inUse: Bool) -> Answer {
        waiting = inUse ? level : .normal
        return inUse ? .nothing : Self.answer(to: level)
    }

    /// Nothing uses the model any more.
    public mutating func quiet() -> Answer {
        defer { waiting = .normal }
        return Self.answer(to: waiting)
    }

    private static func answer(to level: Level) -> Answer {
        switch level {
        case .normal: .nothing
        case .warning: .trim
        case .critical: .letGo
        }
    }
}
