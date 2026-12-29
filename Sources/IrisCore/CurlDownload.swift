import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#elseif os(Windows)
import WinSDK
#endif

/// One file fetched with the system's own curl into "<name>.part" beside where it goes, so a
/// broken download picks up where it stopped and nothing is written on any other drive (the
/// Mac's own networking stages a download on the startup disk first, whatever it's told).
///
/// Guarantees:
/// - On macOS/Linux, curl runs behind a pipe-watched `/bin/sh` wrapper whose write-end is
///   `FD_CLOEXEC` in this process; if the helper exits, crashes, or is `SIGKILL`'d, the kernel
///   closes the pipe and the wrapper kills curl within milliseconds (never leaving an orphan).
/// - On Windows, curl is placed in a kill-on-close Job Object for the same lifetime guarantee.
/// - An exclusive lock on `<file>.part.lock` ensures two writers can never touch one `.part`.
public enum CurlDownload {
    public enum Failure: Error, Equatable {
        case noCurl
        case stopped(Int32, String)
        /// The file ended at another size than promised.
        case wrongSize
        /// Another writer still holds the lock on this `.part` file.
        case busy
    }

    public static var binary: URL? {
        #if os(Windows)
        let root = ProcessInfo.processInfo.environment["SystemRoot"] ?? "C:\\Windows"
        let path = URL(fileURLWithPath: root).appendingPathComponent("System32").appendingPathComponent("curl.exe")
        #else
        let path = URL(fileURLWithPath: "/usr/bin/curl")
        #endif
        return FileManager.default.fileExists(atPath: path.path) ? path : nil
    }

    public static func size(of file: URL) -> Int64? {
        (try? FileManager.default.attributesOfItem(atPath: file.path)[.size] as? NSNumber)?.int64Value
    }

    // MARK: - Active process registry (for hold & helper shutdown)

    private final class ActiveRun: @unchecked Sendable {
        let id = Foundation.UUID()
        let process: Process
        private let lock = NSLock()
        private var stopAction: (() -> Void)?

        init(process: Process, stop: @escaping () -> Void) {
            self.process = process
            self.stopAction = stop
        }

        func stop() {
            let fn: (() -> Void)? = lock.withLock {
                let f = stopAction
                stopAction = nil
                return f
            }
            fn?()
        }
    }

    private final class Registry: @unchecked Sendable {
        static let shared = Registry()
        private let lock = NSLock()
        private var active: [Foundation.UUID: ActiveRun] = [:]

        func add(_ run: ActiveRun) {
            lock.withLock { active[run.id] = run }
        }

        func remove(_ id: Foundation.UUID) {
            lock.withLock { active[id] = nil }
        }

        func all() -> [ActiveRun] {
            lock.withLock { Array(active.values) }
        }
    }

    /// Stops every running curl process and waits for each to exit. Called on helper exit and
    /// `hold` so no child process outlives the helper or keeps writing after a hold completes.
    public static func terminateAll() {
        let runs = Registry.shared.all()
        for run in runs {
            run.stop()
        }
        for run in runs {
            // Never `waitUntilExit` (see `ended`).
            while run.process.isRunning { Thread.sleep(forTimeInterval: 0.01) }
        }
    }

    /// Waits until `p` has ended, also in a cancelled task (`Task.sleep` would throw at once).
    /// Not `waitUntilExit`: called on another thread than the one that started `p`, it can sleep
    /// for ever once `p` has ended, and the download with it.
    private static func ended(_ p: Process) async {
        while p.isRunning {
            await withCheckedContinuation { go in
                DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(20)) { go.resume() }
            }
        }
    }

    // MARK: - Exclusive .part writer lock

    /// Exclusive lock on `<part>.lock` held for the entire duration curl runs, preventing two
    /// writers from ever racing on the same `.part` across restarts or concurrent calls.
    private final class PartLock: @unchecked Sendable {
        private let lockURL: URL
        #if os(Windows)
        private var handle: HANDLE?
        #else
        private var fd: Int32 = -1
        #endif

        private init(lockURL: URL) {
            self.lockURL = lockURL
        }

        static func acquire(for part: URL, timeoutSeconds: Double = 5.0) async throws -> PartLock {
            let lockURL = part.appendingPathExtension("lock")
            let lock = PartLock(lockURL: lockURL)
            let deadline = Date().addingTimeInterval(timeoutSeconds)
            while true {
                try Task.checkCancellation()
                if lock.tryAcquireOnce() {
                    return lock
                }
                if Date() >= deadline {
                    throw Failure.busy
                }
                try await Task.sleep(nanoseconds: 50_000_000)
            }
        }

        private func tryAcquireOnce() -> Bool {
            #if os(Windows)
            let wide: [UInt16] = Array(lockURL.nativeFileSystemPath.utf16) + [0]
            let h = CreateFileW(
                wide,
                UInt32(GENERIC_READ) | UInt32(GENERIC_WRITE),
                0, // exclusive: no other reader or writer can open while held
                nil,
                DWORD(OPEN_ALWAYS),
                DWORD(FILE_ATTRIBUTE_NORMAL),
                nil
            )
            if h == INVALID_HANDLE_VALUE {
                return false
            }
            handle = h
            return true
            #else
            let opened = open(lockURL.path, O_CREAT | O_RDWR | O_CLOEXEC, 0o644)
            guard opened >= 0 else { return false }
            if flock(opened, LOCK_EX | LOCK_NB) == 0 {
                fd = opened
                return true
            }
            close(opened)
            return false
            #endif
        }

        /// Releases the lock and removes the lock file. Call only after curl has exited.
        func release() {
            #if os(Windows)
            if let h = handle {
                handle = nil
                CloseHandle(h)
                try? FileManager.default.removeItem(at: lockURL)
            }
            #else
            if fd >= 0 {
                let current = fd
                fd = -1
                // Safe to unlink while holding the lock because curl has already exited before
                // release() is called, so nothing writes to `.part` anymore.
                try? FileManager.default.removeItem(at: lockURL)
                _ = flock(current, LOCK_UN)
                close(current)
            }
            #endif
        }

        deinit {
            release()
        }
    }

    #if os(Windows)
    /// Holds a Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    private final class WindowsKillJob: @unchecked Sendable {
        private var handle: HANDLE?

        init?(assigning processIdentifier: Int32) {
            guard let job = CreateJobObjectW(nil, nil) else { return nil }
            var info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION()
            info.BasicLimitInformation.LimitFlags = DWORD(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info,
                DWORD(MemoryLayout<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>.size)
            )
            guard ok else {
                CloseHandle(job)
                return nil
            }
            guard let proc = OpenProcess(
                DWORD(PROCESS_SET_QUOTA | PROCESS_TERMINATE),
                false,
                DWORD(bitPattern: processIdentifier)
            ) else {
                CloseHandle(job)
                return nil
            }
            defer { CloseHandle(proc) }
            guard AssignProcessToJobObject(job, proc) else {
                CloseHandle(job)
                return nil
            }
            handle = job
        }

        func close() {
            if let h = handle {
                handle = nil
                CloseHandle(h)
            }
        }

        deinit {
            close()
        }
    }
    #endif

    // Once curl has exited there is no work left for the pipe reader. On Linux a
    // SIGTERM sent while the subshell is starting can leave it blocked in read.
    #if os(Linux)
    private static let stopPipeReader = "KILL"
    #else
    private static let stopPipeReader = "TERM"
    #endif

    // POSIX death-pipe watchdog: duplicates stdin (the pipe from this process) to fd 3, runs
    // curl with stdin=/dev/null and fd 3 closed, and starts a subshell blocked in builtin `read`
    // on fd 3. The moment this process closes the pipe write-end (on cancel, exit, crash, or
    // SIGKILL), `read` returns EOF and the subshell kills curl with SIGTERM then SIGKILL.
    // Waiting on curl before exiting guarantees the wrapper is never gone while curl is still alive.
    private static let posixWatchdogScript = """
    exec 3<&0
    "$@" </dev/null 3<&- &
    c=$!
    trap 'kill -TERM "$c" 2>/dev/null; sleep 0.2; kill -KILL "$c" 2>/dev/null; wait "$c" 2>/dev/null; exit 143' TERM INT
    (IFS= read -r _ <&3; kill -TERM "$c" 2>/dev/null; sleep 0.2; kill -KILL "$c" 2>/dev/null) &
    w=$!
    exec 3<&-
    wait "$c"
    rc=$?
    kill -\(stopPipeReader) "$w" 2>/dev/null
    wait "$w" 2>/dev/null
    exit "$rc"
    """

    /// How curl's exit says a try broke off, for the ones worth trying again.
    static func broke(status: Int32, stderr: String) -> DownloadRetries.Break? {
        switch status {
        case 5, 6, 7: return .noConnection // proxy or host not found, refused
        case 28: return .silent
        case 16, 18, 35, 52, 55, 56, 92: return .cut // closed, reset, or TLS or HTTP/2 broke
        case 22: // "The requested URL returned error: 503"
            let code = stderr.components(separatedBy: "error: ").last.flatMap { Int($0.prefix(3)) } ?? 0
            return code == 408 || code == 429 || (500 ..< 600).contains(code) ? .cut : nil
        default: return nil
        }
    }

    /// Fetches `url` into `file`.part and leaves it there, whole: the caller checks it and gives
    /// it its name. `progress` hears the bytes on disk so far. A download that breaks off carries
    /// on by itself for as long as `DownloadRetries` says; `pause` waits those seconds.
    public static func fetch(_ url: URL, toPartOf file: URL, bytes: Int64, curl: URL? = binary,
                             pause: @Sendable (Int) async throws -> Void = { try await Task.sleep(nanoseconds: UInt64($0) * 1_000_000_000) },
                             progress: @escaping @Sendable (Int64) -> Void) async throws -> URL {
        let part = file.appendingPathExtension("part")
        guard let curl else { throw Failure.noCurl }
        let partLock = try await PartLock.acquire(for: part)
        defer { partLock.release() }

        let fm = FileManager.default
        // Whole already (stopped between the last byte and its name): nothing to ask for. curl
        // would ask for the rest of a finished file and be told there's none.
        if bytes > 0, let have = size(of: part) {
            if have == bytes { return part }
            if have > bytes { try? fm.removeItem(at: part) }
        }

        // The trying again is ours, not curl's `--retry`: up to 8.16 that cuts the file back to
        // where its run began first, and it never tries again after a closed line.
        var retries = DownloadRetries(have: size(of: part) ?? 0)
        var resuming = true
        var startedOver = false
        while true {
            try Task.checkCancellation()
            // `-C -` from the first byte too: it carries on from whatever is there.
            let result = try await runOnce(url: url, part: part, curl: curl, resume: resuming, progress: progress)
            if result.status == 0 {
                // An empty file gets no .part from curl.
                if bytes == 0, size(of: part) == nil { _ = fm.createFile(atPath: part.path, contents: nil) }
                guard size(of: part) == bytes else {
                    try? fm.removeItem(at: part)
                    throw Failure.wrongSize
                }
                return part
            }
            // The server won't send just the rest (curl 33, or HTTP 416): all of it again, once.
            let isRangeError = resuming && (result.status == 33 || (result.status == 22 && result.stderr.contains("416")))
            if isRangeError, !startedOver {
                try? fm.removeItem(at: part)
                startedOver = true
                resuming = false
                continue
            }
            resuming = true
            // It broke after the last byte: whole, and nothing left to ask for.
            if bytes > 0, size(of: part) == bytes { return part }
            if let end = broke(status: result.status, stderr: result.stderr),
               let seconds = retries.wait(after: end, have: size(of: part) ?? 0) {
                try await pause(seconds)
                continue
            }
            // curl's own codes for no connection: 6 (host), 7 (connect), 28 (timed out), 35 (TLS), 56 (receive).
            if [6, 7, 28, 35, 56].contains(result.status) {
                throw URLError(.notConnectedToInternet, userInfo: [FailureReason.curlStatus: Int(result.status)])
            }
            throw Failure.stopped(result.status, String(result.stderr.prefix(200)))
        }
    }

    private static func runOnce(
        url: URL,
        part: URL,
        curl: URL,
        resume: Bool,
        progress: @escaping @Sendable (Int64) -> Void
    ) async throws -> (status: Int32, stderr: String) {
        let fm = FileManager.default
        var curlArgs = [
            "-L", "--fail", "--silent", "--show-error",
            "--connect-timeout", "15",
            "--speed-limit", "1000",
            "--speed-time", "30",
        ]
        if resume {
            curlArgs += ["-C", "-"]
        }
        curlArgs += ["-o", part.nativeFileSystemPath, url.absoluteString]

        // curl's error line goes to a file read once it has exited: nothing to drain while it
        // runs (a pipe left unread can fill and stall it on Windows) and no reader racing a close.
        let errorsURL = fm.temporaryDirectory.appendingPathComponent("iris-curl-\(Foundation.UUID().uuidString).txt")
        _ = fm.createFile(atPath: errorsURL.path, contents: nil)
        let errors = try FileHandle(forWritingTo: errorsURL)
        var errorsOpen = true
        defer {
            if errorsOpen { try? errors.close() }
            try? fm.removeItem(at: errorsURL)
        }

        let p = Process()
        p.standardError = errors
        p.standardOutput = FileHandle.nullDevice

        #if os(Windows)
        p.executableURL = curl
        p.arguments = curlArgs
        var winJob: WindowsKillJob?
        let activeRun = ActiveRun(process: p) {
            if p.isRunning { p.terminate() }
        }
        try p.run()
        winJob = WindowsKillJob(assigning: p.processIdentifier)
        defer { winJob?.close() }
        #else
        let deathPipe = Pipe()
        // Ensure the child never inherits the write-end: only this process holds it open, so if
        // this process dies (even SIGKILL), EOF fires immediately in the child watchdog.
        _ = fcntl(deathPipe.fileHandleForWriting.fileDescriptor, F_SETFD, FD_CLOEXEC)
        let arguments = ["-c", posixWatchdogScript, "iris-curl", curl.path] + curlArgs
        #if os(Linux)
        // Swift worker threads can have SIGCHLD and SIGTERM blocked. A shell that inherits
        // that mask can wait forever after curl exits, with its pipe watcher still running.
        // Reset these signals in the child only, before starting the shell.
        p.executableURL = URL(fileURLWithPath: "/usr/bin/env")
        p.arguments = ["--default-signal=CHLD,TERM,INT", "/bin/sh"] + arguments
        #else
        p.executableURL = URL(fileURLWithPath: "/bin/sh")
        p.arguments = arguments
        #endif
        p.standardInput = deathPipe

        let closeLock = NSLock()
        var writerOpen = true
        let closeDeathPipe: @Sendable () -> Void = {
            closeLock.withLock {
                guard writerOpen else { return }
                writerOpen = false
                try? deathPipe.fileHandleForWriting.close()
            }
        }
        let activeRun = ActiveRun(process: p, stop: closeDeathPipe)
        do {
            try p.run()
        } catch {
            try? deathPipe.fileHandleForReading.close()
            closeDeathPipe()
            throw error
        }
        // Close parent's copy of the read-end right away.
        try? deathPipe.fileHandleForReading.close()
        defer { closeDeathPipe() }
        #endif

        Registry.shared.add(activeRun)
        defer { Registry.shared.remove(activeRun.id) }

        do {
            try await withTaskCancellationHandler {
                while p.isRunning {
                    try await Task.sleep(nanoseconds: 250_000_000)
                    progress(size(of: part) ?? 0)
                }
            } onCancel: {
                activeRun.stop()
            }
        } catch {
            activeRun.stop()
            await ended(p)
            throw error
        }
        // Closed before reading: Windows may not share a file still open for writing.
        try? errors.close()
        errorsOpen = false
        let said = String(decoding: ((try? Data(contentsOf: errorsURL)) ?? Data()).prefix(4096), as: UTF8.self)
        return (p.terminationStatus, said)
    }

    /// Flushes a finished `.part` to disk (`fsync`) and atomically gives it its final name,
    /// retrying briefly on Windows for transient antivirus/Defender file locks.
    public static func finish(_ part: URL, as file: URL) throws {
        // A failed flush or rename leaves the previous file intact. Close the handle
        // before replacing it, since Windows may otherwise refuse the rename.
        do {
            let fh = try FileHandle(forUpdating: part)
            defer { try? fh.close() }
            try fh.synchronize()
        }

        #if os(Windows)
        let delaysMs: [UInt32] = [0, 100, 200, 400, 800, 1500]
        let fromWide: [UInt16] = Array(part.nativeFileSystemPath.utf16) + [0]
        let toWide: [UInt16] = Array(file.nativeFileSystemPath.utf16) + [0]
        var lastErr: DWORD = 0
        for delay in delaysMs {
            if delay > 0 { Sleep(delay) }
            if MoveFileExW(fromWide, toWide, DWORD(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
                return
            }
            lastErr = GetLastError()
            // Retry on sharing/lock violations (Defender scanning the freshly closed .part).
            if lastErr != UInt32(ERROR_SHARING_VIOLATION) && lastErr != UInt32(ERROR_ACCESS_DENIED) && lastErr != UInt32(ERROR_LOCK_VIOLATION) {
                break
            }
        }
        if lastErr == UInt32(ERROR_ACCESS_DENIED) { throw CocoaError(.fileWriteNoPermission) }
        if lastErr == UInt32(ERROR_DISK_FULL) { throw CocoaError(.fileWriteOutOfSpace) }
        throw NSError(domain: "Win32", code: Int(lastErr))
        #else
        guard rename(part.path, file.path) == 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }
        #endif
    }
}
