import Foundation

/// How far a download is, as the bar shows it: never back, except when a file came wrong and is
/// fetched again, which starts a new round. News of it can arrive in any order, so what was said
/// before the new round mustn't put the bar back to nearly done, where it would then stay.
public struct DownloadBar: Sendable {
    private var share: Double
    private var round = 0

    public init(share: Double = 0) { self.share = share }

    /// Whether `share`, said in `round`, is what to show now.
    public mutating func hears(_ share: Double, round: Int) -> Bool {
        guard round > self.round || (round == self.round && share >= self.share) else { return false }
        self.share = share
        self.round = round
        return true
    }
}

/// Which round a download is in. Read where the news happens, not where it arrives.
public final class DownloadRounds: @unchecked Sendable {
    private let lock = NSLock()
    private var round = 0

    public init() {}

    public var now: Int { lock.withLock { round } }
    public func next() -> Int { lock.withLock { round += 1; return round } }
}
