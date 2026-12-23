// The brain: the Swift app's engine and rewriter, for the GPUI app. One JSON object a line on
// stdin (a request), one a line on stdout (an answer or news). Nothing on stdout but these;
// logs go to stderr.
//
// Requests (`op`):
//   hello                      → {event:"hello", models:[…], recommended, chosen, backend, fast_prefetch, capabilities}
//   configure {model, idleMinutes, onboarded} → hello again (the chosen model may change)
//   load {model?, allowDownload} (news comes as `state` events)
//   unload
//   delete {model}             → hello (frees the model's folders on disk, as Settings' Delete does)
//   check {id, text, mode:{id,label,instruction}, retry, background?, glossary, styleRules}
//                              → {event:"partial_delta", id, offset, text, kind:"stream"|"patch"} … then finished | failed
//   cancel {id}
//   prewarm {mode, glossary, styleRules}
//   selftest {forceVariant?, modelPath?}
//                              → {event:"selftest", ok, abi, hasLlama, backend, error?}: the llama.cpp
//                                shim's ABI, its CPU backend and (given modelPath) a tokenizer-only
//                                load of that file. `error` only when something failed.
// News: {event:"state", state:"idle"|"downloading"|"loading"|"ready"|"failed", fraction?, model?,
//        failure?:{sentence, canRetry, kind}}, each followed by hello (a download puts a model
//        on disk).

import Foundation
import IrisCore
#if os(Windows)
import ucrt
import WinSDK
#endif

// MARK: - Out

/// Writes one line of JSON to the original stdout pipe, one writer at a time.
/// Duplicates fd 1 and redirects fd 1 → stderr so stray `print()` calls from any library
/// can never corrupt the JSON-lines IPC stream.
final class Out: @unchecked Sendable {
    static let shared = Out()
    private let lock = NSLock()
    private let pipe: FileHandle

    private init() {
        #if os(Windows)
        // The C runtime's names; it has no STDOUT_FILENO (stdout is 1, stderr 2).
        let dupFd = _dup(1)
        if dupFd >= 0 {
            _ = _dup2(2, 1)
            pipe = FileHandle(fileDescriptor: dupFd, closeOnDealloc: true)
        } else {
            pipe = FileHandle.standardOutput
        }
        #else
        let dupFd = dup(STDOUT_FILENO)
        if dupFd >= 0 {
            _ = dup2(STDERR_FILENO, STDOUT_FILENO)
            pipe = FileHandle(fileDescriptor: dupFd, closeOnDealloc: true)
        } else {
            pipe = FileHandle.standardOutput
        }
        #endif
    }

    func send(_ object: [String: Any]) {
        guard var data = try? JSONSerialization.data(withJSONObject: object, options: []) else { return }
        data.append(0x0A)
        lock.lock()
        pipe.write(data)
        lock.unlock()
    }
}

func log(_ s: String) {
    FileHandle.standardError.write(("brain: " + s + "\n").data(using: .utf8)!)
}
// The engine (`Engines.swift`): MLX on the Mac, llama.cpp on Windows.

// MARK: - Encoding

func encode(_ state: BrainState) -> [String: Any] {
    switch state {
    case .idle: return ["event": "state", "state": "idle"]
    case .downloading(let m, let f): return ["event": "state", "state": "downloading", "model": m, "fraction": f]
    case .loading(let m): return ["event": "state", "state": "loading", "model": m]
    case .ready(let m): return ["event": "state", "state": "ready", "model": m]
    case .failed(let m, let failure):
        return ["event": "state", "state": "failed", "model": m, "failure": encode(failure)]
    }
}

func encode(_ failure: ModelFailure) -> [String: Any] {
    let kind: String
    var extra: [String: Any] = [:]
    switch failure {
    case .noRoom(let needed, let free):
        kind = "noRoom"
        extra = ["needed": needed, "free": free]
    case .noRoomOn(let drive, let needed, let free):
        kind = "noRoom"
        extra["drive"] = drive
        if let needed { extra["needed"] = needed }
        if let free { extra["free"] = free }
    case .away(let drive): kind = "away"; extra = ["drive": drive]
    case .cantHold(let drive): kind = "cantHold"; extra = ["drive": drive]
    case .noAccess(let drive): kind = "noAccess"; extra = ["drive": drive]
    case .offline: kind = "offline"
    case .notDownloaded: kind = "notDownloaded"
    case .other: kind = "other"
    }
    return ["kind": kind, "sentence": failure.sentence, "canRetry": failure.canRetry].merging(extra) { a, _ in a }
}

func encode(_ note: ProblemNote) -> [String: Any] {
    ["note": note.note, "lead": note.lead, "detail": note.detail, "canRetry": note.canRetry, "circled": note.circled]
}

func encode(_ segment: WordDiff.Segment) -> [String] {
    switch segment {
    case .same(let s): return ["same", s]
    case .removed(let s): return ["removed", s]
    case .added(let s): return ["added", s]
    }
}

func encode(_ r: RewriteResult) -> [String: Any] {
    var out: [String: Any] = [
        "mode": r.mode.id, "original": r.original, "text": r.text,
        "segments": r.segments.map(encode), "translated": r.translated,
        "latencyMs": r.latencyMs, "changedWords": r.changedWords,
    ]
    if let v = r.verdict {
        switch v {
        case .unchanged: out["verdict"] = "unchanged"
        case .minor: out["verdict"] = "minor"
        case .heavy: out["verdict"] = "heavy"
        }
    }
    return out
}

func mode(_ any: Any?) -> Mode? {
    guard let d = any as? [String: Any], let id = d["id"] as? String else { return nil }
    if id == Mode.fix.id { return .fix }
    return Mode(id: id, label: d["label"] as? String ?? id, instruction: d["instruction"] as? String ?? "")
}

/// The folder the person chose for the models; nil for the usual one.
func place(_ any: Any?) -> ModelPlace? {
    guard let d = any as? [String: Any], let path = d["path"] as? String, !path.isEmpty else { return nil }
    return ModelPlace(folder: URL(fileURLWithPath: path, isDirectory: true),
                      drive: d["drive"] as? String ?? "that drive",
                      largestFile: (d["largestFile"] as? NSNumber)?.int64Value)
}

// MARK: - The brain

/// Lock-protected hold flag readable directly from the stdin thread so `check` and `prewarm`
/// are refused immediately during `{"op":"hold","on":true}`.
final class HoldState: @unchecked Sendable {
    static let shared = HoldState()
    private let lock = NSLock()
    private var held = false

    var isHeld: Bool { lock.withLock { held } }
    func set(_ on: Bool) { lock.withLock { held = on } }
}

/// Lock-protected map of in-flight foreground & background check tasks so `cancel` and
/// foreground preemption fire in <0.1 ms directly on the stdin reader thread without waiting
/// on `actor Brain` or any `DispatchSemaphore`.
final class ActiveChecks: @unchecked Sendable {
    static let shared = ActiveChecks()
    private let lock = NSLock()
    private var foreground: [Int: (token: Foundation.UUID, task: Task<Void, Never>)] = [:]
    private var background: (id: Int, token: Foundation.UUID, task: Task<Void, Never>)? = nil

    func hasActiveForeground() -> Bool {
        lock.withLock { !foreground.isEmpty }
    }

    /// Cancels every active foreground and background check and awaits their completion.
    func cancelAllAndWait() async {
        let tasks: [Task<Void, Never>] = lock.withLock {
            var all = Array(foreground.values.map(\.task))
            foreground.removeAll(keepingCapacity: true)
            if let bg = background {
                all.append(bg.task)
                background = nil
            }
            return all
        }
        for t in tasks { t.cancel() }
        for t in tasks { await t.value }
    }

    /// Registers a foreground check and immediately cancels any prior foreground OR background check.
    func registerForeground(id: Int, token: Foundation.UUID, task: Task<Void, Never>) {
        let toCancel: [Task<Void, Never>] = lock.withLock {
            var old: [Task<Void, Never>] = foreground.values.map(\.task)
            foreground.removeAll(keepingCapacity: true)
            if let bg = background {
                old.append(bg.task)
                background = nil
            }
            foreground[id] = (token, task)
            return old
        }
        for t in toCancel { t.cancel() }
    }

    /// Registers a speculative background check; returns `false` (without storing) if any foreground
    /// check is currently active, and cancels any prior background check otherwise.
    func registerBackground(id: Int, token: Foundation.UUID, task: Task<Void, Never>) -> Bool {
        let (accepted, prevBg): (Bool, Task<Void, Never>?) = lock.withLock {
            if !foreground.isEmpty {
                return (false, nil)
            }
            let prev = background?.task
            background = (id, token, task)
            return (true, prev)
        }
        prevBg?.cancel()
        return accepted
    }

    /// Cancels only the check matching `id` (foreground or background).
    func cancel(id: Int) {
        let task: Task<Void, Never>? = lock.withLock {
            if let fg = foreground.removeValue(forKey: id) {
                return fg.task
            }
            if let bg = background, bg.id == id {
                background = nil
                return bg.task
            }
            return nil
        }
        task?.cancel()
    }

    func done(id: Int, token: Foundation.UUID) {
        lock.withLock {
            if foreground[id]?.token == token {
                foreground[id] = nil
            }
            if let bg = background, bg.id == id, bg.token == token {
                background = nil
            }
        }
    }
}

/// Serializes `hello` snapshots independently from `Brain` so filesystem model scans in
/// `onState` never block `check`, `cancel`, or `prewarm`.
actor ModelsReporter {
    static let shared = ModelsReporter()
    private var wasDownloading = false
    private var folderToken = 0

    func setFolderToken(_ token: Int) {
        folderToken = token
    }

    func sendModels() async {
        // Capture folderToken BEFORE any await so an in-flight onState() snapshot started before
        // configure's setFolderToken() can never emit the new token with stale `chosen`/`models`
        // across an actor reentrancy boundary.
        let token = folderToken
        let models: [[String: Any]] = await engine.models().map { info in
            let files: [[String: Any]] = info.files.map { f in
                ["path": f.path, "bytes": f.bytes, "sha256": f.sha256 ?? NSNull()]
            }
            return [
                "id": info.id,
                "downloadSize": info.downloadSize,
                "downloadBytes": info.downloadBytes,
                "modelBytes": info.modelBytes,
                "downloaded": info.downloaded,
                "busy": info.busy,
                "movedPaths": info.movedPaths,
                "ownPaths": info.ownPaths,
                "largestFileBytes": info.largestFileBytes,
                "files": files,
            ]
        }
        let chosen = await engine.chosen()
        let caps = await engine.capabilities()
        let held = await engine.isHeld()
        let folderThere = ModelPlace.chosen?.isThere ?? true
        Out.shared.send([
            "event": "hello",
            "models": models,
            "recommended": engine.recommended,
            "chosen": chosen,
            // The folder in use, and the usual one (native OS separators).
            "folder": (ModelPlace.chosen?.folder ?? engine.usualFolder).nativeFileSystemPath,
            "usualFolder": engine.usualFolder.nativeFileSystemPath,
            "folderToken": token,
            "folderThere": folderThere,
            "held": held,
            "backend": caps.backendId,
            "fast_prefetch": caps.supportsFastPrefetch,
            "capabilities": caps.toJSON(),
        ])
    }

    func onState(_ state: BrainState) async {
        let isDownloading: Bool = if case .downloading = state { true } else { false }
        let transitioned = isDownloading != wasDownloading
        wasDownloading = isDownloading
        // Refresh disk status on every non-progress transition (and when entering downloading),
        // skipping redundant 10 Hz filesystem scans during active download ticks.
        if !isDownloading || transitioned {
            await sendModels()
        }
    }
}

/// Starts a `check` immediately off the stdin reader thread and registers its task synchronously
/// in `ActiveChecks`, so a subsequent `cancel` or foreground check preempts in <0.1 ms with zero
/// head-of-line wait behind `ModelsReporter` or `Brain`.
func startCheck(_ req: [String: Any]) {
    guard let id = req["id"] as? Int, let text = req["text"] as? String, let m = mode(req["mode"]) else { return }
    let retry = req["retry"] as? Bool ?? false
    let background = req["background"] as? Bool ?? false
    if HoldState.shared.isHeld {
        if !background {
            let note = ProblemNote(
                note: "moving my model. try in a moment",
                lead: "moving the model",
                detail: "Iris is moving its model right now. Try again once it finishes.",
                canRetry: true
            )
            Out.shared.send(["event": "failed", "id": id, "problem": encode(note), "checkFailed": true])
        }
        return
    }
    if background && ActiveChecks.shared.hasActiveForeground() {
        return
    }
    let glossary = req["glossary"] as? [String] ?? []
    let styleRules = req["styleRules"] as? [String] ?? []
    let foreign = req["looksForeign"] as? Bool
    let explicitIntervalMs = (req["partialIntervalMs"] as? Int).map { max(0, $0) }
    let token = Foundation.UUID()
    let priority: TaskPriority = background ? .utility : .userInitiated
    let genPriority: GenerationPriority = background ? .background : .foreground
    let task = Task(priority: priority) {
        defer { ActiveChecks.shared.done(id: id, token: token) }
        do {
            if Task.isCancelled { return }
            let fixProto = await engine.fixProtocol()
            let caps = await engine.capabilities()
            let lightMode = await engine.isLightMode()
            if Task.isCancelled { return }
            // Sync Rewriter's emit cadence to the IPC interval (90 ms Windows, 120 ms light mode;
            // 16 ms Mac adapting to 33 ms past 800 B inside Rewriter) so cleaning never outruns IPC.
            let requestedIntervalMs = explicitIntervalMs ?? caps.recommendedPartialIntervalMs
            let effectiveIntervalMs = requestedIntervalMs > 16
                ? (lightMode ? max(requestedIntervalMs, 120) : requestedIntervalMs)
                : requestedIntervalMs
            let rw = Rewriter(generator: engine.generator,
                              glossary: glossary,
                              styleRules: styleRules,
                              isForeign: { body in
                                  if let foreign { return foreign }
                                  return await engine.looksForeign(body)
                              },
                              fixProtocol: fixProto,
                              timeLimitScale: caps.timeLimitScale,
                              partialIntervalMs: effectiveIntervalMs)
            var lastSentText = ""
            func emitDelta(_ p: String, kind: String) {
                guard p != lastSentText else { return }
                let offset = Rewriter.commonPrefixUTF8Offset(lastSentText, p)
                let tailIdx = p.utf8.index(p.utf8.startIndex, offsetBy: offset)
                let delta = String(p[tailIdx...])
                lastSentText = p
                Out.shared.send([
                    "event": "partial_delta",
                    "id": id,
                    "offset": offset,
                    "text": delta,
                    "kind": kind,
                ])
            }
            for try await event in rw.run(text, mode: m, retry: retry, priority: genPriority) {
                if Task.isCancelled { return }
                switch event {
                case .partial(let p):
                    emitDelta(p, kind: "stream")
                case .partialPatch(let p):
                    emitDelta(p, kind: "patch")
                case .finished(let r):
                    Out.shared.send(["event": "finished", "id": id, "result": encode(r)])
                }
            }
        } catch {
            // Cancelled by the app (`cancel`, or preempted by a foreground check): it isn't
            // waiting. Anything else, the engine stopping it too (the model was switched
            // or unloaded mid-check), is said, so the panel never waits for ever.
            if Task.isCancelled { return }
            log("check \(id): \(error)")
            // Whether the check itself failed (another try can help) or getting the model did.
            Out.shared.send(["event": "failed", "id": id, "problem": encode(engine.problem(error, draft: text)),
                             "checkFailed": error is RewriteError || error is CancellationError])
        }
    }
    if background {
        if !ActiveChecks.shared.registerBackground(id: id, token: token, task: task) {
            task.cancel()
        }
    } else {
        ActiveChecks.shared.registerForeground(id: id, token: token, task: task)
    }
}

actor Brain {
    func handle(_ req: [String: Any]) async {
        let op = req["op"] as? String ?? ""
        switch op {
        case "hello":
            await ModelsReporter.shared.sendModels()

        case "configure":
            // The folder first: which models are on disk, and so which one Iris starts on, is
            // read from it. Also clears failed(away) even when the path is unchanged and ends a hold.
            await engine.setPlace(place(req["modelFolder"]))
            HoldState.shared.set(false)
            // The model chosen in Settings, or (none chosen yet) the one the app would start
            // on. When the drive is away and model is null, keep the current choice (no chooseStarting).
            if let raw = req["model"] as? String, await engine.choose(raw) {
            } else if ModelPlace.chosen?.isThere ?? true {
                let setUpBefore = req["onboarded"] as? Bool ?? false
                await engine.chooseStarting(setUpBefore: setUpBefore)
            }
            if let minutes = req["idleMinutes"] as? Int {
                await engine.setIdleUnload(minutes: minutes)
            }
            if let light = req["lightMode"] as? Bool {
                await engine.setLightMode(light)
            }
            // Stamp the new folderToken only once place + choice have both settled, so an
            // intermediate unload state event can never emit the new token prematurely.
            if let token = (req["folderToken"] as? NSNumber)?.intValue {
                await ModelsReporter.shared.setFolderToken(token)
            }
            await ModelsReporter.shared.sendModels()

        case "hold":
            let on = req["on"] as? Bool ?? true
            if on {
                HoldState.shared.set(true)
                await ActiveChecks.shared.cancelAllAndWait()
                await engine.setHeld(true)
            } else {
                await engine.setHeld(false)
                HoldState.shared.set(false)
            }
            Out.shared.send(["event": "held", "on": on])

        case "refresh":
            await engine.refreshPlace()
            await ModelsReporter.shared.sendModels()

        case "load":
            if HoldState.shared.isHeld { return }
            let id = req["model"] as? String
            let allow = req["allowDownload"] as? Bool ?? false
            Task {
                do { try await engine.load(id, allowDownload: allow) } catch {
                    log("load: \(error)")
                    if engine.isNotDownloaded(error) {
                        await ModelsReporter.shared.sendModels()
                    }
                }
            }

        case "unload":
            await engine.unload()

        case "delete":
            if HoldState.shared.isHeld {
                await ModelsReporter.shared.sendModels()
                return
            }
            guard let raw = req["model"] as? String else { return }
            await engine.delete(raw)
            await ModelsReporter.shared.sendModels()

        case "check":
            startCheck(req)

        case "cancel":
            if let id = req["id"] as? Int {
                ActiveChecks.shared.cancel(id: id)
            }

        case "prewarm":
            guard let m = mode(req["mode"]) else { return }
            let glossary = req["glossary"] as? [String] ?? []
            let styleRules = req["styleRules"] as? [String] ?? []
            Task {
                let fixProto = await engine.fixProtocol()
                let rw = Rewriter(generator: engine.generator,
                                  glossary: glossary,
                                  styleRules: styleRules,
                                  fixProtocol: fixProto,
                                  timeLimitScale: engine.timeLimitScale)
                await rw.prewarm(mode: m)
            }

        case "selftest":
            // Awaited here, not in a Task of its own: the reader waits for `handle`, so the answer
            // is out before an end of input right after the request (CI's `echo … | iris-brain`)
            // can exit the process. A diagnostic, so holding the next line back is fine.
            let forceVariant = req["forceVariant"] as? String
            let modelPath = req["modelPath"] as? String
            Out.shared.send(await engineSelftest(forceVariant: forceVariant, modelPath: modelPath))

        default:
            log("unknown request: \(op)")
        }
    }
}

// MARK: - Main

// Isolate stdout for JSON-lines IPC before anything in MLX/Foundation can call `print()`.
_ = Out.shared

#if os(Windows)
// Before any library loads: DLLs only from the brain's own folder and System32 (never the current
// directory or PATH, where a planted ggml.dll would run), and no system dialog for a crash or a
// missing DLL (a headless helper would hang behind it instead of exiting for the app to see).
do {
    let loadLibrarySearchApplicationDir: DWORD = 0x0000_0200  // LOAD_LIBRARY_SEARCH_APPLICATION_DIR
    let loadLibrarySearchSystem32: DWORD = 0x0000_0800  // LOAD_LIBRARY_SEARCH_SYSTEM32
    if SetDefaultDllDirectories(loadLibrarySearchApplicationDir | loadLibrarySearchSystem32) == false {
        log("SetDefaultDllDirectories failed (\(GetLastError()))")
    }
    let semFailCriticalErrors: UINT = 0x0001  // SEM_FAILCRITICALERRORS
    let semNoGPFaultErrorBox: UINT = 0x0002  // SEM_NOGPFAULTERRORBOX
    _ = SetErrorMode(semFailCriticalErrors | semNoGPFaultErrorBox)
    // WerSetFlags(WER_FAULT_REPORTING_NO_UI), looked up at run time so nothing more is linked.
    if let kernel32 = GetModuleHandleA("kernel32.dll"), let symbol = GetProcAddress(kernel32, "WerSetFlags") {
        typealias WerSetFlagsFn = @convention(c) (DWORD) -> HRESULT
        let werFaultReportingNoUI: DWORD = 0x0000_0020  // WER_FAULT_REPORTING_NO_UI
        _ = unsafeBitCast(symbol, to: WerSetFlagsFn.self)(werFaultReportingNoUI)
    }
}
#endif
let brain = Brain()
Task {
    await engine.observe { state in
        Out.shared.send(encode(state))
        Task { await ModelsReporter.shared.onState(state) }
    }
}
// Requests in order, each handed to the brain as it arrives; `cancel`, `check`, and `prewarm`
// dispatch directly off the stdin reader thread with zero semaphore/actor head-of-line wait,
// while lifecycle requests (`configure`, `unload`, `delete`, `selftest`) remain strictly ordered.
// On macOS, a raw Foundation Thread has no RunLoop to drain autoreleased Objective-C objects
// (e.g. from JSONSerialization), so each request runs inside its own autoreleasepool.
let processLine: (String) -> Void = { line in
    guard let data = line.data(using: .utf8),
          let req = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
        log("not JSON: \(line.prefix(80))")
        return
    }
    let op = req["op"] as? String ?? ""
    if op == "cancel" {
        if let id = req["id"] as? Int {
            ActiveChecks.shared.cancel(id: id)
        }
        return
    }
    if op == "check" {
        startCheck(req)
        return
    }
    if op == "prewarm" {
        if HoldState.shared.isHeld { return }
        guard let m = mode(req["mode"]) else { return }
        let glossary = req["glossary"] as? [String] ?? []
        let styleRules = req["styleRules"] as? [String] ?? []
        Task {
            let fixProto = await engine.fixProtocol()
            let rw = Rewriter(generator: engine.generator,
                              glossary: glossary,
                              styleRules: styleRules,
                              fixProtocol: fixProto,
                              timeLimitScale: engine.timeLimitScale)
            await rw.prewarm(mode: m)
        }
        return
    }
    if op == "hash" {
        guard let id = (req["id"] as? NSNumber)?.intValue, let path = req["path"] as? String else { return }
        Task.detached(priority: .utility) {
            let digest = try? IrisSHA256.hashFile(at: URL(fileURLWithPath: path))
            Out.shared.send(["event": "hashed", "id": id, "sha256": digest ?? NSNull()])
        }
        return
    }
    let sem = DispatchSemaphore(value: 0)
    Task { await brain.handle(req); sem.signal() }
    sem.wait()
}
let input = Thread {
    while let line = readLine(strippingNewline: true) {
        #if os(macOS)
        autoreleasepool { processLine(line) }
        #else
        processLine(line)
        #endif
    }
    // The app went away: so does the brain. Always stop any running curl first so it never
    // outlives the helper as an orphan, and let engines that need teardown unload for at most 2 s.
    CurlDownload.terminateAll()
    if engine.stopsBeforeExit {
        let unloaded = DispatchSemaphore(value: 0)
        Task {
            await engine.unload()
            unloaded.signal()
        }
        _ = unloaded.wait(timeout: .now() + 2)
    }
    CurlDownload.terminateAll()
    fflush(nil)
    #if os(Windows)
    // Not `exit`: its DLL_PROCESS_DETACH runs the C runtime's and libomp's teardown, which can
    // hang on threads llama.cpp left parked. The system frees all of it either way.
    TerminateProcess(GetCurrentProcess(), 0)
    #elseif os(macOS)
    // Without the C++ teardown `exit` runs: MLX's Metal queues destroyed while a check is still
    // on the GPU trap (1 in 5 quits during a check). The system frees all of it either way.
    _exit(0)
    #else
    exit(0)
    #endif
}
input.start()
dispatchMain()
