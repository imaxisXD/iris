import CryptoKit
import Foundation
import Testing
@testable import IrisCore
@testable import IrisEngine

/// The usual folder's download against a stand-in server: no network, and no clock (`pause` only
/// counts). Mac only, as the download is.
@Suite(.serialized) struct UsualDownloadTests {
    private static let commit = String(repeating: "d", count: 40)
    private static let repo = "org/model", folder = "models--org--model"
    private static let weights = Data((0 ..< 3_000_000).map { UInt8(truncatingIfNeeded: $0 &* 31 >> 5) })
    private static let config = Data(#"{"model_type":"made_up"}"#.utf8)
    private static let sha = SHA256.hash(data: weights).map { String(format: "%02x", $0) }.joined()
    /// `git hash-object` of `config`.
    private static let git = "8a4a87ebb191f8f785ca2b41c95fdf4e36cf9939"

    /// What the server does with one request for the weights: how far it gets, and how it ends.
    enum Turn {
        case whole, breaksAt(Int), says(Int), wrongByte, flat(until: Int?), offline
        /// Sends up to there and then nothing, the line still open.
        case hangsAt(Int)
        /// Gives up waiting for the server, as the system does after half a minute.
        case silent
        /// The rest, but from another byte than asked for, or with a byte too many.
        case anotherPart, tooMuchRest
        /// Not the file at all, as a page to sign in on.
        case anotherSize
        /// Doesn't say how much there is, and then ends early or brings too much.
        case untold(Int)
    }

    final class Server: URLProtocol {
        nonisolated(unsafe) static var turns: [Turn] = []
        nonisolated(unsafe) static var ranges: [String?] = []
        nonisolated(unsafe) static var listed = 0
        /// The small file is refused, so what's here of it stays a half file.
        nonisolated(unsafe) static var refusesConfig = false
        /// What comes in place of the small file the first time: a page that doesn't say how long it is.
        nonisolated(unsafe) static var page: Data?
        nonisolated(unsafe) static var configRanges: [String?] = []
        nonisolated(unsafe) static var partial: URL?
        static let lock = NSLock()

        override class func canInit(with _: URLRequest) -> Bool { true }
        override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
        override func stopLoading() {}

        private func answer(_ status: Int, _ headers: [String: String], _ body: Data, breaks: Bool = false) {
            client?.urlProtocol(self, didReceive: HTTPURLResponse(
                url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)!, cacheStoragePolicy: .notAllowed)
            if !body.isEmpty { client?.urlProtocol(self, didLoad: body) }
            if breaks { client?.urlProtocol(self, didFailWithError: URLError(.networkConnectionLost)) } else { client?.urlProtocolDidFinishLoading(self) }
        }

        /// Sends the bytes, and breaks once they're on disk: an error right behind them can overtake them.
        private func answer(_ status: Int, _ headers: [String: String], _ body: Data, breaksAt end: Int) {
            client?.urlProtocol(self, didReceive: HTTPURLResponse(
                url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)!, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: body)
            Thread.detachNewThread { [self] in
                for _ in 0 ..< 5000 where (Self.partial.flatMap { CurlDownload.size(of: $0) } ?? 0) < Int64(end) { usleep(1000) }
                client?.urlProtocol(self, didFailWithError: URLError(.networkConnectionLost))
            }
        }

        override func startLoading() {
            let path = request.url!.path
            if path.hasPrefix("/api/") {
                Self.lock.withLock { Self.listed += 1 }
                let list = """
                [{"type":"file","path":"model.safetensors","size":\(weights.count),"oid":"\(git)","lfs":{"oid":"\(sha)","size":\(weights.count),"pointerSize":135}},
                 {"type":"file","path":"config.json","size":\(config.count),"oid":"\(git)"},{"type":"file","path":"README.md","size":9,"oid":"\(git)"}]
                """
                return answer(200, [:], Data(list.utf8))
            }
            if path.hasSuffix("config.json") {
                if Self.lock.withLock({ Self.refusesConfig }) { return answer(404, [:], Data()) }
                let range = request.value(forHTTPHeaderField: "Range")
                let page: Data? = Self.lock.withLock {
                    Self.configRanges.append(range)
                    defer { Self.page = nil }
                    return Self.page
                }
                if let page { return answer(200, [:], page) }
                guard let from = range.flatMap({ Int($0.dropFirst(6).dropLast()) }) else {
                    return answer(200, ["Content-Length": "\(config.count)"], config)
                }
                return answer(206, ["Content-Range": "bytes \(from)-\(config.count - 1)/\(config.count)"], Data(config[from...]))
            }
            let range = request.value(forHTTPHeaderField: "Range")
            let turn: Turn = Self.lock.withLock {
                Self.ranges.append(range)
                return Self.turns.isEmpty ? .whole : Self.turns.removeFirst()
            }
            let from = range.flatMap { Int($0.dropFirst(6).dropLast()) } ?? 0
            let status = from > 0 ? 206 : 200
            var headers = ["Content-Length": "\(weights.count - from)"]
            if from > 0 { headers["Content-Range"] = "bytes \(from)-\(weights.count - 1)/\(weights.count)" }
            switch turn {
            case .whole: answer(status, headers, weights[from...])
            case .breaksAt(let end): answer(status, headers, weights[from ..< end], breaksAt: end)
            case .says(let code): answer(code, [:], Data())
            case .wrongByte:
                var bad = Data(weights[from...])
                bad[bad.startIndex + 5] ^= 1
                answer(status, headers, bad)
            case .flat(let end):
                answer(200, ["Content-Length": "\(weights.count)"], weights[..<(end ?? weights.count)], breaks: end != nil)
            case .offline: client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet))
            case .silent: client?.urlProtocol(self, didFailWithError: URLError(.timedOut))
            case .hangsAt(let end):
                client?.urlProtocol(self, didReceive: HTTPURLResponse(
                    url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)!, cacheStoragePolicy: .notAllowed)
                if end > from { client?.urlProtocol(self, didLoad: weights[from ..< end]) }
            case .anotherPart:
                headers["Content-Range"] = "bytes \(from + 1)-\(weights.count - 1)/\(weights.count)"
                answer(206, headers, weights[from...])
            case .tooMuchRest: answer(206, headers, weights[from...] + Data([0]))
            case .anotherSize: answer(200, ["Content-Length": "\(weights.count - 1)"], weights.dropLast())
            case .untold(let count):
                answer(200, [:], count <= weights.count ? weights.prefix(count) : weights + Data(count: count - weights.count))
            }
        }
    }

    private final class Heard: @unchecked Sendable {
        let lock = NSLock()
        var waits: [Int] = [], startedOver = 0, shares: [Double] = []
    }

    private func hub() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("iris-usual-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    @discardableResult
    private func fetch(into hub: URL, ours: Bool = true, _ turns: [Turn]) async throws -> Heard {
        Server.lock.withLock { Server.turns = turns; Server.ranges = []; Server.partial = partial(hub) }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [Server.self]
        let heard = Heard()
        Self.last = heard
        try await UsualDownload.fetch(
            repo: Self.repo, revision: Self.commit, hub: hub, ours: ours, configuration: configuration,
            pause: { s in heard.lock.withLock { heard.waits.append(s) } },
            startedOver: { heard.lock.withLock { heard.startedOver += 1 } }
        ) { share in heard.lock.withLock { heard.shares.append(share) } }
        return heard
    }
    private nonisolated(unsafe) static var last = Heard()

    private func file(_ hub: URL, _ name: String) -> URL { hub.appendingPathComponent("\(Self.folder)/\(name)") }
    private func partial(_ hub: URL) -> URL { file(hub, "blobs/\(Self.sha).incomplete") }
    private func isWhole(_ hub: URL) -> Bool {
        let file = file(hub, "snapshots/\(Self.commit)/model.safetensors")
        return (try? Data(contentsOf: file)) == Self.weights
            && (try? FileManager.default.destinationOfSymbolicLink(atPath: file.path)) == "../../blobs/\(Self.sha)"
            && !FileManager.default.fileExists(atPath: partial(hub).path)
    }
    private func leftAt(_ hub: URL, _ bytes: Int) throws {
        try FileManager.default.createDirectory(at: file(hub, "blobs"), withIntermediateDirectories: true)
        try Self.weights.prefix(bytes).write(to: partial(hub))
    }

    @Test func aBrokenLineCarriesOnByItself() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        let heard = try await fetch(into: hub, [.breaksAt(1_200_000), .breaksAt(2_700_000), .whole])
        #expect(Server.ranges == [nil, "bytes=1200000-", "bytes=2700000-"])
        #expect(heard.waits == [1, 1])
        #expect(isWhole(hub))
        #expect((try? Data(contentsOf: file(hub, "snapshots/\(Self.commit)/config.json"))) == Self.config)
        #expect(heard.shares == heard.shares.sorted())
        // All there: nothing more is asked for, not even the list.
        let listed = Server.listed
        try await fetch(into: hub, [.says(500)])
        #expect(Server.ranges.isEmpty && Server.listed == listed)
    }

    @Test func thePartFromLastTimeIsCarriedOnAndChecked() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        try leftAt(hub, 2_900_000)
        try await fetch(into: hub, [.whole])
        #expect(Server.ranges == ["bytes=2900000-"])
        #expect(isWhole(hub))
    }

    @Test func aLineThatNeverComesBackIsGivenUpAndKeepsWhatIsHere() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        await #expect(throws: URLError.self) {
            try await fetch(into: hub, [.breaksAt(2_000_000)] + Array(repeating: .offline, count: 20))
        }
        #expect(Self.last.waits == [1, 2, 4, 8])
        #expect(CurlDownload.size(of: partial(hub)) == 2_000_000)
        // Pressed again with still no internet: said after two more tries.
        await #expect(throws: URLError.self) { try await fetch(into: hub, Array(repeating: .offline, count: 20)) }
        #expect(Self.last.waits == [1, 2])
        #expect(CurlDownload.size(of: partial(hub)) == 2_000_000)
    }

    /// One flipped bit: fetched again once by itself, and never accepted.
    @Test func aWrongFileIsFetchedAgainOnce() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        #expect(try await fetch(into: hub, [.wrongByte, .whole]).startedOver == 1)
        #expect(Server.ranges == [nil, nil])
        #expect(isWhole(hub))

        let other = try self.hub()
        defer { try? FileManager.default.removeItem(at: other) }
        await #expect(throws: CurlDownload.Failure.wrongSize) { try await fetch(into: other, Array(repeating: .wrongByte, count: 9)) }
        #expect(Server.ranges.count == 2)
        #expect(!FileManager.default.fileExists(atPath: partial(other).path))
        #expect(!FileManager.default.fileExists(atPath: file(other, "blobs/\(Self.sha)").path))
    }

    /// A server (or a proxy) that only ever sends the whole file: what's here stays, and it's asked
    /// for all of it once.
    @Test func aServerThatOnlySendsAllOfIt() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        try await fetch(into: hub, [.breaksAt(2_000_000), .flat(until: nil)])
        #expect(Server.ranges == [nil, "bytes=2000000-"])
        #expect(isWhole(hub))

        let other = try self.hub()
        defer { try? FileManager.default.removeItem(at: other) }
        try leftAt(other, 2_000_000)
        await #expect(throws: URLError.self) { try await fetch(into: other, Array(repeating: .flat(until: 1_000_000), count: 9)) }
        #expect(Server.ranges.count == 2)
        #expect(CurlDownload.size(of: partial(other)) == 2_000_000)
    }

    @Test func aBadMomentIsWaitedOutAndARefusalIsLeftToTheClient() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        try leftAt(hub, 1_500_000)
        for code in [401, 404, 407, 416] {
            await #expect(throws: UsualDownload.Refused.self) { try await fetch(into: hub, [.says(code)]) }
            #expect(Server.ranges == ["bytes=1500000-"] && Self.last.waits.isEmpty)
            #expect(CurlDownload.size(of: partial(hub)) == 1_500_000)
        }
        // Nothing was lost on the way.
        try await fetch(into: hub, [.says(503), .says(429), .whole])
        #expect(Self.last.waits == [1, 2])
        #expect(isWhole(hub))
    }

    /// What a newer version of the model leaves of the old one's download, unless it's being written.
    /// Hugging Face's Python tools hold another lock than its Swift one, and name their files apart.
    @Test func thePartialOfAReplacedVersionGoes() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        let old = String(repeating: "1", count: 64), busy = String(repeating: "2", count: 64)
        let pythonBusy = String(repeating: "3", count: 64), pythons = "\(Self.sha).1a2b3c4d"
        try leftAt(hub, 10)
        for name in [old, busy, pythonBusy, pythons] { try Data("x".utf8).write(to: file(hub, "blobs/\(name).incomplete")) }
        let locks = hub.appendingPathComponent(".locks/\(Self.folder)")
        try FileManager.default.createDirectory(at: locks.appendingPathComponent("blobs"), withIntermediateDirectories: true)
        let held = ["blobs/\(busy).lock", "\(pythonBusy).lock"].map { open(locks.appendingPathComponent($0).path, O_CREAT | O_RDWR, 0o644) }
        defer { held.forEach { close($0) } }
        for fd in held { #expect(flock(fd, LOCK_EX | LOCK_NB) == 0) }
        try await fetch(into: hub, [.whole])
        #expect(!FileManager.default.fileExists(atPath: file(hub, "blobs/\(old).incomplete").path))
        for name in [busy, pythonBusy, pythons] {
            #expect(FileManager.default.fileExists(atPath: file(hub, "blobs/\(name).incomplete").path))
        }
        #expect(isWhole(hub))
    }

    /// A model that isn't Iris's own is other apps' too: their half files are left alone.
    @Test func halfFilesOfAModelThatIsNotOursStay() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        let other = file(hub, "blobs/\(String(repeating: "1", count: 64)).incomplete")
        try leftAt(hub, 10)
        try Data("x".utf8).write(to: other)
        try await fetch(into: hub, ours: false, [.whole])
        #expect(FileManager.default.fileExists(atPath: other.path))
        #expect(isWhole(hub))
    }

    /// Whether `task` ends within a few seconds. One that never does mustn't hang the tests too.
    private func ends<T>(_ task: Task<T, Error>) async -> Bool {
        let ended = Flag()
        Task { _ = await task.result; ended.up() }
        for _ in 0 ..< 1000 where !ended.isUp { try? await Task.sleep(for: .milliseconds(10)) }
        return ended.isUp
    }
    private final class Flag: @unchecked Sendable {
        private let lock = NSLock()
        private var flag = false
        func up() { lock.withLock { flag = true } }
        var isUp: Bool { lock.withLock { flag } }
    }

    /// Gets round to waiting only when the request has long ended, as on a busy Mac.
    private final class Late: UsualDownload.End, @unchecked Sendable {
        override func wait(starting start: @Sendable () -> Void) async throws {
            await withCheckedContinuation { go in
                DispatchQueue.global().asyncAfter(deadline: .now() + 0.2) { go.resume() }
            }
            try await super.wait(starting: start)
        }
    }

    /// Stop in the moment between making a request and waiting for it: the request ends before
    /// anybody listens, and the download still has to.
    @Test func stopJustAsARequestStartsEndsIt() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        try leftAt(hub, 0)
        let rest = try UsualDownload.Rest(of: 10, into: partial(hub), sha: nil, end: Late()) { _ in }
        let task = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            try await rest.run(URLRequest(url: URL(string: "http://127.0.0.1:9/never")!), configuration: .ephemeral, allAgainIsFine: true)
        }
        try #require(await ends(task))
        await #expect(throws: URLError.self) { try await task.value }
    }

    /// Stop halfway through a file: over soon, what came is kept, and the file is free for the next time.
    @Test func stopHalfwayKeepsWhatCameAndLetsGo() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        let task = Task { try await fetch(into: hub, [.hangsAt(1_300_000)]) }
        while CurlDownload.size(of: partial(hub)) != 1_300_000 { try await Task.sleep(for: .milliseconds(5)) }
        task.cancel()
        try #require(await ends(task))
        await #expect(throws: CancellationError.self) { _ = try await task.value }
        #expect(CurlDownload.size(of: partial(hub)) == 1_300_000)
        try await fetch(into: hub, [.whole])
        #expect(Server.ranges == ["bytes=1300000-"])
        #expect(isWhole(hub))
    }

    /// Stop at any moment at all.
    @Test func stopAtAnyMomentEnds() async throws {
        for i in 0 ..< 200 {
            let hub = try hub()
            defer { try? FileManager.default.removeItem(at: hub) }
            let task = Task { try await fetch(into: hub, [.hangsAt(100_000)]) }
            try await Task.sleep(for: .microseconds(i * 40))
            task.cancel()
            try #require(await ends(task))
        }
    }

    /// Hugging Face's client, asked next, adds what such a server sends to what's here unseen. So
    /// nothing may be here by then, neither of this file nor of another one, whichever failed first.
    @Test func anAnswerThatIsNotTheRestOfTheFileLeavesNothingToAddTo() async throws {
        Server.lock.withLock { Server.refusesConfig = true }
        defer { Server.lock.withLock { Server.refusesConfig = false } }
        for turn in [Turn.anotherPart, .tooMuchRest] {
            let hub = try hub()
            defer { try? FileManager.default.removeItem(at: hub) }
            try leftAt(hub, 1_000_000)
            let other = file(hub, "blobs/\(Self.git).incomplete")
            try Self.config.prefix(5).write(to: other)
            await #expect(throws: UsualDownload.Refused.self) { try await fetch(into: hub, [turn]) }
            for gone in [partial(hub), other, file(hub, "blobs/\(Self.sha)")] {
                #expect(!FileManager.default.fileExists(atPath: gone.path))
            }
        }
    }

    /// A page to sign in on instead of the file: gigabytes that are here already must not go for it.
    @Test func anAnswerThatIsNotTheFileAtAllKeepsWhatIsHere() async throws {
        for turn in [Turn.anotherSize, .untold(3_000_001)] {
            let hub = try hub()
            defer { try? FileManager.default.removeItem(at: hub) }
            try leftAt(hub, 1_000_000)
            await #expect(throws: UsualDownload.Refused.self) { try await fetch(into: hub, [turn]) }
            #expect(try Data(contentsOf: partial(hub)) == Self.weights.prefix(1_000_000))
        }
    }

    /// A page to sign in on, shorter than the small file it came for, and then the rest of the real
    /// one. Together they have the right size, and only git's name for the file tells them apart: kept,
    /// they were a model that wouldn't open until somebody deleted it.
    @Test func aPageWithTheRestOfTheFileBehindItIsNotTheFile() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        Server.lock.withLock { Server.page = Data("<html>".utf8); Server.configRanges = [] }
        let heard = try await fetch(into: hub, [.whole])
        #expect(Server.configRanges == [nil, "bytes=6-", nil])
        #expect(heard.startedOver == 1)
        #expect((try? Data(contentsOf: file(hub, "snapshots/\(Self.commit)/config.json"))) == Self.config)
        #expect(isWhole(hub))
    }

    /// An end that looks like a good one but came too soon, and one long silence.
    @Test func anEarlyEndAndASilenceAreCarriedOnFrom() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        let heard = try await fetch(into: hub, [.untold(1_500_000), .silent, .whole])
        #expect(Server.ranges == [nil, "bytes=1500000-", "bytes=1500000-"])
        #expect(heard.waits == [1, 2])
        #expect(isWhole(hub))
    }

    /// Two Irises never write the same file: the second waits, and Stop ends the wait.
    @Test func anotherIrisWritingItIsWaitedForUntilStop() async throws {
        let hub = try hub()
        defer { try? FileManager.default.removeItem(at: hub) }
        try leftAt(hub, 100)
        let locks = hub.appendingPathComponent(".locks/\(Self.folder)/blobs")
        try FileManager.default.createDirectory(at: locks, withIntermediateDirectories: true)
        let fd = open(locks.appendingPathComponent("\(Self.sha).lock").path, O_CREAT | O_RDWR, 0o644)
        #expect(flock(fd, LOCK_EX | LOCK_NB) == 0)
        let config = file(hub, "snapshots/\(Self.commit)/config.json")
        let task = Task { try await fetch(into: hub, [.whole]) }
        while !FileManager.default.fileExists(atPath: config.path) { try await Task.sleep(for: .milliseconds(5)) }
        #expect(Server.ranges.isEmpty)
        task.cancel()
        await #expect(throws: CancellationError.self) { _ = try await task.value }
        #expect(CurlDownload.size(of: partial(hub)) == 100)
        close(fd)
        try await fetch(into: hub, [.whole])
        #expect(isWhole(hub))
    }
}
