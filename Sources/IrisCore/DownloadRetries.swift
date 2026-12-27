/// When a download that broke off carries on by itself, and when to stop trying and say so.
///
/// It counts tries in a row that got nowhere, never time: a line that keeps breaking but brings
/// a little more each time goes on for as long as it takes, and one that brings nothing is given
/// up after about 15 seconds of waiting, so "no internet" is said while someone is still looking.
public struct DownloadRetries: Sendable {
    /// How a try ended.
    public enum Break: Equatable, Sendable {
        /// Nobody to talk to: no internet, no such host, refused.
        case noConnection
        /// Nothing came for so long that the try was given up: half a minute or more has gone by.
        case silent
        /// The line broke, or the server had a bad moment (HTTP 5xx, 429).
        case cut
    }

    /// Fewer new bytes than this isn't getting anywhere: a line dying after every few kilobytes
    /// must not keep Iris at it for ever.
    public static let enough: Int64 = 1_000_000

    private var furthest: Int64
    private var gained = false
    private var tries = 0
    private var silences = 0

    /// `have` bytes are already here from before.
    public init(have: Int64) { furthest = have }

    /// A try ended with `have` bytes here. How many seconds to wait before the next one, or nil
    /// when it's time to give up.
    public mutating func wait(after end: Break, have: Int64) -> Int? {
        if have - furthest >= Self.enough {
            furthest = have
            gained = true
            tries = 0
            silences = 0
        }
        tries += 1
        // Never connected at all: soon said. A line that has worked gets the benefit of the doubt.
        guard tries <= (gained || end == .cut ? 4 : 2) else { return nil }
        // One silence is forgiven, and leaves the other tries be: a Mac waking from sleep finds its
        // line long dead, and the network not back for some seconds.
        if end == .silent { silences += 1 }
        guard silences <= (gained ? 1 : 0) else { return nil }
        return 1 << (tries - 1)
    }
}
