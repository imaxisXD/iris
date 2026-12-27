import CryptoKit
import Foundation
import HuggingFace
import IrisCore

/// Gets a model into the usual folder, Hugging Face's own cache, so that a download that breaks
/// off carries on from where it was. Hugging Face's client can't: it keeps nothing of a file that
/// broke off. Here every file is written as it comes, under the name that client itself carries on
/// from (`blobs/<etag>.incomplete`), so either of them can finish what the other began.
///
/// It stays on the Mac's own networking, as that client does, so a proxy or a company certificate
/// set up on this Mac goes on working; curl knows nothing of the Mac's proxy. (A download task
/// keeps its file to itself until it's whole. A data task hands over the bytes as they come.)
enum UsualDownload {
    /// The server said something this has no use for. Hugging Face's client gets the last word: it
    /// sends the person's token, and may know what to make of it.
    struct Refused: Error { let why: String }

    /// The server is having a bad moment (HTTP 5xx, 408, 429).
    private struct Unwell: Error { let status: Int }

    private struct File {
        let path: String
        let bytes: Int64
        /// Its name in `blobs/`.
        let name: String
        let sha256: String?
        let url: URL
    }

    /// Everything the engines read of one pinned commit. `progress` hears the share that's here;
    /// `startedOver` that a file turned out wrong and is coming again from its first byte. `ours`
    /// is a model Iris itself publishes: only there are the half files of older versions cleared.
    static func fetch(repo: String, revision: String, hub: URL, ours: Bool,
                      configuration: URLSessionConfiguration = .default,
                      pause: @escaping @Sendable (Int) async throws -> Void = { try await Task.sleep(for: .seconds($0)) },
                      startedOver: @escaping @Sendable () -> Void = {},
                      progress: @escaping @Sendable (Double) -> Void) async throws {
        guard revision.count == 40, revision.allSatisfy(\.isHexDigit), let id = Repo.ID(rawValue: repo) else {
            throw Refused(why: "not a pinned commit")
        }
        let fm = FileManager.default
        let cache = HubCache(cacheDirectory: hub)
        let snapshot = cache.snapshotsDirectory(repo: id, kind: .model).appendingPathComponent(revision)
        // Gigabytes aren't for the web cache.
        configuration.urlCache = nil

        let listing: DriveDownload.Listing
        do {
            let session = URLSession(configuration: configuration)
            defer { session.finishTasksAndInvalidate() }
            listing = try await DriveDownload.listing(repo: repo, revision: revision, in: hub, session: session)
        } catch {
            try Task.checkCancellation()
            // With some of it here from before, the client may find what it needs without a line.
            if ModelFailure.isOffline(error), !fm.fileExists(atPath: snapshot.path) { throw error }
            throw Refused(why: "no file list: \(kind(of: error))")
        }
        let files = try listing.entries.filter(\.isWanted).sorted { $0.bytes > $1.bytes }.map { entry in
            guard let name = ModelFiles.blobName(oid: entry.oid, lfs: entry.lfs?.oid),
                  let url = DriveDownload.resolveURL(
                    host: DriveDownload.host, repo: repo, revision: revision, entryPath: entry.path)
            else { throw Refused(why: "no name for \(entry.path)") }
            return File(path: entry.path, bytes: entry.bytes, name: name, sha256: entry.lfs?.oid?.lowercased(), url: url)
        }
        guard !files.isEmpty else { throw Refused(why: "nothing in the file list") }

        let blobs = cache.blobsDirectory(repo: id, kind: .model)
        try fm.createDirectory(at: blobs, withIntermediateDirectories: true)
        if ours { removeReplaced(in: blobs, keeping: Set(files.map(\.name)), cache: cache) }

        let tally = Tally(total: files.reduce(0) { $0 + $1.bytes }, progress: progress)
        do {
            try await withThrowingTaskGroup(of: Void.self) { group in
                for (i, file) in files.enumerated() {
                    // As many at once as Hugging Face's client.
                    if i >= 8 { try await group.next() }
                    group.addTask {
                        let there = snapshot.appendingPathComponent(file.path)
                        if size(there) != file.bytes {
                            let blob = blobs.appendingPathComponent(file.name)
                            try await get(file, as: blob, cache: cache, configuration: configuration,
                                          tally: tally, pause: pause, startedOver: startedOver)
                            try await cache.storeFile(
                                at: blob, repo: id, kind: .model, revision: revision, filename: file.path, etag: file.name)
                        }
                        tally.set(file.path, file.bytes)
                    }
                }
                try await group.waitForAll()
            }
        } catch let refused as Refused where tally.wrongRest {
            // Hugging Face's client would ask that server for the rest too, and add whatever comes
            // without looking at it. With nothing here it asks for all of each file. Only then: any
            // other answer (a page to sign in on, say) it never adds, and what's here is still good.
            // Up to 8 files, and no model has more, the group has waited for all of them, so it
            // doesn't matter which one failed first.
            for file in files { removePart(of: file.name, in: blobs, cache: cache) }
            throw refused
        }
    }

    private static func size(_ file: URL) -> Int64? { CurlDownload.size(of: file.resolvingSymlinksInPath()) }

    /// One file whole in `blobs/`, by one Iris at a time.
    private static func get(_ file: File, as blob: URL, cache: HubCache, configuration: URLSessionConfiguration,
                            tally: Tally, pause: @Sendable (Int) async throws -> Void,
                            startedOver: @Sendable () -> Void) async throws {
        if size(blob) == file.bytes { return }
        let lock = try BlobLock(for: blob, cache: cache)
        defer { lock.release() }
        while try !lock.take() { try await Task.sleep(for: .milliseconds(250)) }
        // Another Iris may have got it meanwhile.
        if size(blob) == file.bytes { return }

        let part = blob.appendingPathExtension("incomplete")
        var secondTime = false
        while true {
            let digest = try await fill(part, with: file, configuration: configuration, tally: tally, pause: pause)
            // A small file comes without a SHA-256, but its name in `blobs/` is git's for its bytes.
            if try file.sha256 == nil ? DriveDownload.gitName(of: part) == file.name : digest == file.sha256 { break }
            // Not what was promised: none of it can be trusted, so all of it again, once.
            try? FileManager.default.removeItem(at: part)
            if secondTime { throw CurlDownload.Failure.wrongSize }
            secondTime = true
            tally.set(file.path, 0)
            startedOver()
        }
        try CurlDownload.finish(part, as: blob)
    }

    /// Asks for the rest of `file` until it's all in `part`, and returns its SHA-256.
    private static func fill(_ part: URL, with file: File, configuration: URLSessionConfiguration,
                             tally: Tally, pause: @Sendable (Int) async throws -> Void) async throws -> String {
        let fm = FileManager.default
        if let have = CurlDownload.size(of: part), have > file.bytes { try? fm.removeItem(at: part) }
        if !fm.fileExists(atPath: part.path), !fm.createFile(atPath: part.path, contents: nil) {
            throw CocoaError(.fileWriteUnknown)
        }
        let start = CurlDownload.size(of: part) ?? 0
        tally.set(file.path, start)
        var retries = DownloadRetries(have: start)
        // From the first byte it's hashed as it comes; what was here before is read at the end.
        var hash: SHA256? = start == 0 ? SHA256() : nil
        var tries = 0
        var sentAllAgain = false
        while let have = CurlDownload.size(of: part), have < file.bytes {
            try Task.checkCancellation()
            let rest = try Rest(of: file.bytes, into: part, sha: hash) { tally.set(file.path, $0) }
            // The system's own minute for the first answer; a line that broke once is asked sooner.
            var request = URLRequest(url: file.url, timeoutInterval: tries == 0 ? 60 : 30)
            tries += 1
            request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
            if have > 0 { request.setValue("bytes=\(have)-", forHTTPHeaderField: "Range") }
            do {
                try await rest.run(request, configuration: configuration, allAgainIsFine: !sentAllAgain)
                hash = rest.sha
            } catch {
                try Task.checkCancellation()
                if rest.wasWrong { tally.wrongRest = true }
                hash = rest.sha
                // All of it for the second time: that could go on for ever.
                if sentAllAgain, rest.sendsAllAgain { throw URLError(.networkConnectionLost) }
                sentAllAgain = sentAllAgain || rest.sendsAllAgain
                guard let end = broke(error) else {
                    throw error is URLError ? Refused(why: kind(of: error)) : error
                }
                guard let seconds = retries.wait(after: end, have: rest.have) else {
                    throw ModelFailure.isOffline(error) ? error : Refused(why: kind(of: error))
                }
                try await pause(seconds)
            }
        }
        if let hash { return hash.finalize().map { String(format: "%02x", $0) }.joined() }
        return file.sha256 == nil ? "" : try IrisSHA256.hashFile(at: part)
    }

    /// How a try that ended in `error` broke off, for the ones worth trying again.
    private static func broke(_ error: Error) -> DownloadRetries.Break? {
        if error is Unwell { return .cut }
        switch (error as? URLError)?.code {
        case .notConnectedToInternet, .cannotFindHost, .dnsLookupFailed, .cannotConnectToHost,
             .internationalRoamingOff, .dataNotAllowed: return .noConnection
        case .timedOut: return .silent
        case .networkConnectionLost, .secureConnectionFailed, .badServerResponse, .cannotParseResponse: return .cut
        default: return nil
        }
    }

    /// What to log of an error: its kind alone. All of it can hold the whole address that was asked,
    /// with the pass a file server put in it.
    private static func kind(of error: Error) -> String {
        let error = error as NSError
        return "\(error.domain) \(error.code)"
    }

    /// Partial files of versions this one replaces: nothing will ever finish them. The folder is
    /// everybody's, so only what has the name Iris gives one goes (Hugging Face's Python tools put a
    /// piece of their own in theirs), and nothing that's being written right now.
    private static func removeReplaced(in blobs: URL, keeping names: Set<String>, cache: HubCache) {
        let fm = FileManager.default
        for part in (try? fm.contentsOfDirectory(atPath: blobs.path)) ?? [] where part.hasSuffix(".incomplete") {
            let name = String(part.dropLast(".incomplete".count))
            if !names.contains(name), ModelFiles.isBlobName(name) { removePart(of: name, in: blobs, cache: cache) }
        }
    }

    /// What's here of a file that isn't whole, unless somebody is writing it.
    private static func removePart(of name: String, in blobs: URL, cache: HubCache) {
        // By name, not by a listed URL: that one may come back through `/private`, and its lock
        // would be another file than everybody else's.
        let blob = blobs.appendingPathComponent(name)
        guard let lock = try? BlobLock(for: blob, cache: cache),
              let pythons = try? BlobLock(at: BlobLock.pythonsPath(for: blob, cache: cache)) else { return }
        defer { lock.release(); pythons.release() }
        if (try? lock.take()) == true, (try? pythons.take()) == true {
            try? FileManager.default.removeItem(at: blob.appendingPathExtension("incomplete"))
        }
    }

    /// The share of the model that's here, said ten times a second at most.
    private final class Tally: @unchecked Sendable {
        private let lock = NSLock()
        private let total: Double
        private let progress: @Sendable (Double) -> Void
        private var have: [String: Int64] = [:]
        private var said = -1.0
        private var wrong = false

        /// The server said "here's the rest of the file" (HTTP 206), and it wasn't.
        var wrongRest: Bool {
            get { lock.withLock { wrong } }
            set { lock.withLock { wrong = newValue } }
        }

        init(total: Int64, progress: @escaping @Sendable (Double) -> Void) {
            self.total = Double(max(1, total))
            self.progress = progress
        }

        func set(_ path: String, _ bytes: Int64) {
            lock.withLock {
                have[path] = bytes
                let now = ProcessInfo.processInfo.systemUptime
                guard now - said >= 0.1 else { return }
                said = now
                // Just short of all of it: it's only down once it's been checked.
                progress(min(0.998, Double(have.values.reduce(0, +)) / total))
            }
        }
    }

    /// The lock Hugging Face's client takes on a blob, so the two never write the same one.
    private final class BlobLock: @unchecked Sendable {
        private var fd: Int32

        convenience init(for blob: URL, cache: HubCache) throws {
            try self.init(at: cache.lockPath(for: blob).appendingPathExtension("lock"))
        }

        /// Hugging Face's Python tools lock the same file one folder up.
        static func pythonsPath(for blob: URL, cache: HubCache) -> URL {
            let ours = cache.lockPath(for: blob)
            return ours.deletingLastPathComponent().deletingLastPathComponent()
                .appendingPathComponent(ours.lastPathComponent).appendingPathExtension("lock")
        }

        init(at path: URL) throws {
            try FileManager.default.createDirectory(at: path.deletingLastPathComponent(), withIntermediateDirectories: true)
            fd = open(path.path, O_CREAT | O_RDWR | O_CLOEXEC | O_NOFOLLOW, 0o644)
            if fd < 0 { throw Refused(why: "no lock file: \(errno)") }
        }

        /// False while somebody else has it.
        func take() throws -> Bool {
            if flock(fd, LOCK_EX | LOCK_NB) == 0 { return true }
            if errno == EWOULDBLOCK || errno == EINTR { return false }
            throw Refused(why: "no lock: \(errno)")
        }

        /// The file stays, as the client's do: removing it would let two in.
        func release() {
            guard fd >= 0 else { return }
            close(fd)
            fd = -1
        }

        deinit { release() }
    }

    /// How a request ended, kept until it's asked for. Stop can end one before anybody waits for it,
    /// and that's said only once.
    class End: @unchecked Sendable {
        private let lock = NSLock()
        private var result: Result<Void, Error>?
        private var waiting: CheckedContinuation<Void, Error>?

        func came(_ result: Result<Void, Error>) {
            let waiting: CheckedContinuation<Void, Error>? = lock.withLock {
                guard self.result == nil else { return nil }
                self.result = result
                defer { self.waiting = nil }
                return self.waiting
            }
            waiting?.resume(with: result)
        }

        /// Calls `start`, unless the end has come already, and returns once it has.
        func wait(starting start: @Sendable () -> Void) async throws {
            try await withCheckedThrowingContinuation { (go: CheckedContinuation<Void, Error>) in
                let already: Result<Void, Error>? = lock.withLock {
                    if result == nil { waiting = go }
                    return result
                }
                if let already { go.resume(with: already) } else { start() }
            }
        }
    }

    /// One request for the rest of a file, written to disk as it comes. Its state is only touched
    /// before the request starts, on the session's own queue, and after it has ended.
    final class Rest: NSObject, URLSessionDataDelegate, @unchecked Sendable {
        private(set) var have: Int64
        private(set) var sha: SHA256?
        /// The server ignored that some of it is here.
        private(set) var sendsAllAgain = false
        private var sendsRest = false
        /// What it called the rest of the file wasn't.
        private(set) var wasWrong = false
        private let bytes: Int64
        private let part: FileHandle
        private let onBytes: (Int64) -> Void
        /// How much of what's coming is here already.
        private var skip: Int64 = 0
        private var allAgainIsFine = true
        private var failure: Error?
        private let end: End

        init(of bytes: Int64, into file: URL, sha: SHA256?, end: End = End(), onBytes: @escaping (Int64) -> Void) throws {
            self.end = end
            part = try FileHandle(forWritingTo: file)
            have = Int64(try part.seekToEnd())
            self.bytes = bytes
            self.sha = sha
            self.onBytes = onBytes
        }

        func run(_ request: URLRequest, configuration: URLSessionConfiguration, allAgainIsFine: Bool) async throws {
            self.allAgainIsFine = allAgainIsFine
            let session = URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
            defer {
                session.finishTasksAndInvalidate()
                try? part.close()
            }
            let task = session.dataTask(with: request)
            // Only over once the session says so, also after Stop: until then it may still write.
            try await withTaskCancellationHandler {
                try await end.wait { task.resume() }
            } onCancel: {
                task.cancel()
            }
        }

        func urlSession(_: URLSession, dataTask _: URLSessionDataTask, didReceive response: URLResponse,
                        completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
            failure = objection(to: response)
            completionHandler(failure == nil ? .allow : .cancel)
        }

        /// Why this answer isn't the rest of the file, if it isn't.
        private func objection(to response: URLResponse) -> Error? {
            guard let http = response as? HTTPURLResponse else { return Refused(why: "not HTTP") }
            switch http.statusCode {
            case 206:
                // "bytes 100-199/200"
                let said = (http.value(forHTTPHeaderField: "Content-Range") ?? "").split { " -/".contains($0) }
                guard said.count == 4, Int64(said[1]) == have, said[3] == "*" || Int64(said[3]) == bytes else {
                    wasWrong = true
                    return Refused(why: "another part than asked for")
                }
                sendsRest = true
                return nil
            case 200:
                if http.value(forHTTPHeaderField: "Content-Encoding") == nil,
                   http.expectedContentLength >= 0, http.expectedContentLength != bytes {
                    return Refused(why: "another size than listed")
                }
                // All of it again, from a server that can't send just the rest. What's here is good,
                // so it stays, and the same bytes go by. Once (see `fill`).
                if have > 0 {
                    sendsAllAgain = true
                    if !allAgainIsFine { return URLError(.networkConnectionLost) }
                    skip = have
                }
                return nil
            case 408, 429, 500 ..< 600: return Unwell(status: http.statusCode)
            default: return Refused(why: "HTTP \(http.statusCode)")
            }
        }

        func urlSession(_: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
            guard failure == nil else { return }
            let known = min(skip, Int64(data.count))
            skip -= known
            let new = data.dropFirst(Int(known))
            if new.isEmpty { return }
            do {
                if have + Int64(new.count) > bytes {
                    wasWrong = sendsRest
                    throw Refused(why: "more than listed")
                }
                try part.write(contentsOf: new)
                sha?.update(data: new)
                have += Int64(new.count)
                onBytes(have)
            } catch {
                failure = error
                dataTask.cancel()
            }
        }

        func urlSession(_: URLSession, task _: URLSessionTask, didCompleteWithError error: Error?) {
            // An end without an error can still be early, when the server never said how much there is.
            let error = failure ?? error ?? (have < bytes ? URLError(.networkConnectionLost) : nil)
            end.came(error.map { .failure($0) } ?? .success(()))
        }
    }
}
