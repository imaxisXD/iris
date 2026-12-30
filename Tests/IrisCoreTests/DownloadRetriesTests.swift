import Foundation
import Testing
@testable import IrisCore

/// When a download that broke off is tried again: counted in tries, never in time.
struct DownloadRetriesTests {
    /// The waits until it gives up, `gain` new bytes with each try.
    private func waits(_ end: DownloadRetries.Break, gain: Int64 = 0, limit: Int = 50) -> [Int] {
        var retries = DownloadRetries(have: 0), have: Int64 = 0, out: [Int] = []
        while out.count < limit {
            have += gain
            guard let wait = retries.wait(after: end, have: have) else { break }
            out.append(wait)
        }
        return out
    }

    @Test func noInternetIsSaidSoon() {
        #expect(waits(.noConnection) == [1, 2])
        // A silence has already taken a minute by itself.
        #expect(waits(.silent) == [])
    }

    @Test func aBadMomentGetsAFewTries() {
        #expect(waits(.cut) == [1, 2, 4, 8])
    }

    @Test func aLineThatKeepsBreakingButBringsMoreGoesOn() {
        #expect(waits(.cut, gain: DownloadRetries.enough) == Array(repeating: 1, count: 50))
        #expect(waits(.silent, gain: DownloadRetries.enough) == Array(repeating: 1, count: 50))
    }

    /// Next to nothing with every try would otherwise go on all day.
    @Test func aTrickleDoesNotCount() {
        #expect(waits(.cut, gain: DownloadRetries.enough / 10) == [1, 2, 4, 8])
    }

    @Test func aLineThatWorkedGetsLongerAndAllTriesStartOver() {
        var retries = DownloadRetries(have: 0)
        #expect(retries.wait(after: .noConnection, have: 5_000_000) == 1)
        #expect([2, 4, 8, nil] == (0..<4).map { _ in retries.wait(after: .noConnection, have: 5_000_000) })
        #expect(retries.wait(after: .silent, have: 9_000_000) == 1)
        #expect(retries.wait(after: .silent, have: 9_000_000) == nil)
    }

    /// A Mac waking from sleep: the line it had is long dead, and the network takes a few seconds to
    /// come back. The silence mustn't use up the time for that, only a second one ends it.
    @Test func afterASilenceTheNetworkHasTimeToComeBack() {
        var retries = DownloadRetries(have: 0)
        #expect(retries.wait(after: .silent, have: 5_000_000) == 1)
        #expect([2, 4, 8, nil] == (0..<4).map { _ in retries.wait(after: .noConnection, have: 5_000_000) })

        retries = DownloadRetries(have: 0)
        #expect(retries.wait(after: .silent, have: 5_000_000) == 1)
        #expect(retries.wait(after: .noConnection, have: 5_000_000) == 2)
        #expect(retries.wait(after: .silent, have: 5_000_000) == nil)
    }

    /// Sent all over again from nothing, the same bytes a second time aren't new ones.
    @Test func bytesAlreadySeenAreNotNewOnes() {
        var retries = DownloadRetries(have: 90_000_000)
        #expect(retries.wait(after: .cut, have: 40_000_000) == 1)
        #expect(retries.wait(after: .cut, have: 80_000_000) == 2)
        #expect(retries.wait(after: .cut, have: 90_000_000) == 4)
    }

    @Test func curlsExitCodes() {
        #expect(CurlDownload.broke(status: 6, stderr: "") == .noConnection)
        #expect(CurlDownload.broke(status: 28, stderr: "") == .silent)
        #expect(CurlDownload.broke(status: 18, stderr: "") == .cut)
        #expect(CurlDownload.broke(status: 22, stderr: "curl: (22) The requested URL returned error: 503") == .cut)
        #expect(CurlDownload.broke(status: 22, stderr: "curl: (22) The requested URL returned error: 429 Too Many Requests") == .cut)
        for answer in ["404", "401", "416", "407 Proxy Authentication Required"] {
            #expect(CurlDownload.broke(status: 22, stderr: "curl: (22) The requested URL returned error: \(answer)") == nil)
        }
        // A certificate that isn't trusted, a full disk, a name that can't be: no use trying again.
        for status: Int32 in [60, 77, 23, 3, 33] { #expect(CurlDownload.broke(status: status, stderr: "") == nil) }
    }
}

#if !os(Windows)
/// Saves `script` ready to run. A program of its own writes it: were it this one, a test starting something
/// at that moment would hand it the open file, and Linux won't run a file that's open for writing
/// ("Text file busy").
func saveScript(_ script: String, to file: URL) throws {
    let writer = Process()
    writer.executableURL = URL(fileURLWithPath: "/bin/sh")
    writer.arguments = ["-c", #"printf %s "$1" > "$2" && chmod 755 "$2""#, "save", script, file.path]
    try writer.run()
    while writer.isRunning { usleep(1000) }
    try #require(writer.terminationStatus == 0)
}

/// The trying again around curl, with a stand-in that does what the line is meant to do.
struct CurlDownloadCarriesOnTests {
    private final class Waits: @unchecked Sendable {
        private let lock = NSLock()
        private var seconds: [Int] = []
        func add(_ s: Int) { lock.withLock { seconds.append(s) } }
        var all: [Int] { lock.withLock { seconds } }
    }

    /// A folder with a curl whose run number `n` does `runs[n]` (`$out` is the file, `$have` its
    /// size, `$C` 1 when asked to carry on), and that writes down every line it was called with.
    private func curl(_ runs: [String]) throws -> (dir: URL, curl: URL, file: URL) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("iris-carry-on-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let curl = dir.appendingPathComponent("curl.sh")
        let cases = runs.enumerated().map { "\($0.offset + 1)) \($0.element) ;;" }.joined(separator: "\n")
        try saveScript("""
        #!/bin/sh
        echo "$*" >> "\(dir.path)/calls"
        n=$(wc -l < "\(dir.path)/calls" | tr -d ' ')
        C=0
        while [ $# -gt 0 ]; do
          case "$1" in -C) C=1; shift 2 ;; -o) out="$2"; shift 2 ;; *) shift ;; esac
        done
        have=$(cat "$out" 2>/dev/null | wc -c | tr -d ' ')
        case $n in
        \(cases)
        *) exit 99 ;;
        esac
        """, to: curl)
        return (dir, curl, dir.appendingPathComponent("m.gguf"))
    }

    private func calls(_ dir: URL) -> [String] {
        ((try? String(contentsOf: dir.appendingPathComponent("calls"), encoding: .utf8)) ?? "").split(separator: "\n").map(String.init)
    }

    private let url = URL(string: "https://example.invalid/m.gguf")!

    @Test func aClosedLineCarriesOnFromWhereItWas() async throws {
        let (dir, curl, file) = try curl([
            "printf 01234 > \"$out\"; exit 18",
            "[ $C$have = 15 ] && printf 56789 >> \"$out\"; exit 0",
        ])
        defer { try? FileManager.default.removeItem(at: dir) }
        let waits = Waits()
        let part = try await CurlDownload.fetch(url, toPartOf: file, bytes: 10, curl: curl, pause: { waits.add($0) }) { _ in }
        #expect(try Data(contentsOf: part) == Data("0123456789".utf8))
        #expect(waits.all == [1])
        // curl's own trying again cuts the file back first: never asked for.
        #expect(calls(dir).count == 2 && !calls(dir).contains { $0.contains("--retry") })
    }

    @Test func aLineThatNeverWorksIsGivenUpAndKeepsWhatIsThere() async throws {
        let (dir, curl, file) = try curl(Array(repeating: "exit 56", count: 20))
        defer { try? FileManager.default.removeItem(at: dir) }
        try Data("0123".utf8).write(to: file.appendingPathExtension("part"))
        let waits = Waits()
        await #expect(throws: URLError.self) {
            _ = try await CurlDownload.fetch(url, toPartOf: file, bytes: 10, curl: curl, pause: { waits.add($0) }) { _ in }
        }
        #expect(waits.all == [1, 2, 4, 8])
        #expect(CurlDownload.size(of: file.appendingPathExtension("part")) == 4)
    }

    /// A server that can't send just the rest sends all of it again once, not for ever.
    @Test func allOfItAgainHappensOnce() async throws {
        let (dir, curl, file) = try curl([
            "exit 33", "printf 012345 > \"$out\"; exit 18", "exit 33", "exit 33", "exit 33",
        ])
        defer { try? FileManager.default.removeItem(at: dir) }
        try Data("0123".utf8).write(to: file.appendingPathExtension("part"))
        await #expect(throws: CurlDownload.Failure.self) {
            _ = try await CurlDownload.fetch(url, toPartOf: file, bytes: 10, curl: curl, pause: { _ in }) { _ in }
        }
        #expect(calls(dir).count == 3)
    }

    /// It broke with the last byte in: asking for the rest would be told there's none, and lose it.
    @Test func brokenAfterTheLastByteIsWhole() async throws {
        let (dir, curl, file) = try curl(["printf 0123456789 > \"$out\"; exit 56"])
        defer { try? FileManager.default.removeItem(at: dir) }
        let part = try await CurlDownload.fetch(url, toPartOf: file, bytes: 10, curl: curl, pause: { _ in }) { _ in }
        #expect(try Data(contentsOf: part) == Data("0123456789".utf8))
        #expect(calls(dir).count == 1)
    }

    /// Stop while it waits to try again ends it there: no other try.
    @Test func stopWhileWaitingEndsIt() async throws {
        let (dir, curl, file) = try curl(Array(repeating: "exit 18", count: 20))
        defer { try? FileManager.default.removeItem(at: dir) }
        let waiting = Waits()
        let task = Task {
            try await CurlDownload.fetch(url, toPartOf: file, bytes: 10, curl: curl, pause: {
                waiting.add($0)
                try await Task.sleep(nanoseconds: 3_600_000_000_000)
            }) { _ in }
        }
        while waiting.all.isEmpty { try await Task.sleep(nanoseconds: 5_000_000) }
        task.cancel()
        await #expect(throws: CancellationError.self) { _ = try await task.value }
        #expect(calls(dir).count == 1)
    }
}
#endif
