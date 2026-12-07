// The brain: the Swift app's engine and rewriter, for the GPUI app. One JSON object a line on
// stdin (a request), one a line on stdout (an answer or news). Nothing on stdout but these;
// logs go to stderr.
//
// Requests (`op`):
//   hello                      → {event:"hello", models:[…], recommended, chosen}
//   configure {model, idleMinutes, onboarded} → hello again (the chosen model may change)
//   load {model?, allowDownload} (news comes as `state` events)
//   unload
//   delete {model}             → hello (frees the model's folders on disk, as Settings' Delete does)
//   check {id, text, mode:{id,label,instruction}, retry, glossary, styleRules}
//                              → {event:"partial", id, text} … then finished | failed
//                                (finished's result carries `keep`: words to watch after a Replace)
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
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return }
        lock.lock()
        pipe.write(data)
        pipe.write(Data([0x0A]))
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
    case .noRoom(let needed, let free): kind = "noRoom"; extra = ["needed": needed, "free": free]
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

// MARK: - The brain

actor Brain {
    private var checks: [Int: (token: Foundation.UUID, task: Task<Void, Never>)] = [:]
    private var wasDownloading = false

    /// Which models there are, which are on disk, and the one chosen (serialized on this actor so
    /// a stale snapshot never overtakes `configure` or `delete`).
    func sendModels() async {
        let models: [[String: Any]] = await engine.models().map {
            ["id": $0.id, "downloadSize": $0.downloadSize, "downloadBytes": $0.downloadBytes,
             "modelBytes": $0.modelBytes, "downloaded": $0.downloaded]
        }
        let chosen = await engine.chosen()
        Out.shared.send(["event": "hello", "models": models, "recommended": engine.recommended,
                         "chosen": chosen])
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

    /// Builds the rewriter for a request: the engine, the writer's words and rules, and the
    /// language check.
    func rewriter(_ req: [String: Any]) async -> Rewriter {
        let fixProto = await engine.fixProtocol()
        // Windows' app sends its own language check (it has the dictionaries; the brain there
        // doesn't). The Mac's app asks the Mac's own.
        let foreign = req["looksForeign"] as? Bool
        return Rewriter(generator: engine.generator,
                        glossary: req["glossary"] as? [String] ?? [],
                        styleRules: req["styleRules"] as? [String] ?? [],
                        isForeign: { text in
                            if let foreign { return foreign }
                            return await engine.looksForeign(text)
                        },
                        fixProtocol: fixProto,
                        timeLimitScale: engine.timeLimitScale)
    }

    func handle(_ req: [String: Any]) async {
        let op = req["op"] as? String ?? ""
        switch op {
        case "hello":
            await sendModels()

        case "configure":
            // The model chosen in Settings, or (none chosen yet) the one the app would start
            // on: a Google model already on this Mac for someone set up before, else the one
            // that suits this Mac (`AppSettings.startingModel`).
            if let raw = req["model"] as? String, await engine.choose(raw) {
            } else {
                let setUpBefore = req["onboarded"] as? Bool ?? false
                await engine.chooseStarting(setUpBefore: setUpBefore)
            }
            if let minutes = req["idleMinutes"] as? Int {
                await engine.setIdleUnload(minutes: minutes)
            }
            if let light = req["lightMode"] as? Bool {
                await engine.setLightMode(light)
            }
            await sendModels()

        case "load":
            let id = req["model"] as? String
            let allow = req["allowDownload"] as? Bool ?? false
            Task {
                do { try await engine.load(id, allowDownload: allow) } catch {
                    log("load: \(error)")
                    if engine.isNotDownloaded(error) {
                        await self.sendModels()
                    }
                }
            }

        case "unload":
            await engine.unload()

        case "delete":
            guard let raw = req["model"] as? String else { return }
            await engine.delete(raw)
            await sendModels()

        case "check":
            guard let id = req["id"] as? Int, let text = req["text"] as? String, let m = mode(req["mode"]) else { return }
            let retry = req["retry"] as? Bool ?? false
            let rw = await rewriter(req)
            checks[id]?.task.cancel()
            let token = Foundation.UUID()
            checks[id] = (token, Task {
                do {
                    for try await event in rw.run(text, mode: m, retry: retry) {
                        if Task.isCancelled { return }
                        switch event {
                        case .partial(let p): Out.shared.send(["event": "partial", "id": id, "text": p])
                        case .finished(let r):
                            // The words a writer might put back (names, spellings they meant), for
                            // `LearnWords` to watch for after a Replace.
                            var result = encode(r)
                            let glossary = req["glossary"] as? [String] ?? []
                            result["keep"] = WordWatch.candidates(FixNotes.changes(r.segments), ignoring: glossary)
                                .map { ["from": $0.from, "to": $0.to] }
                            Out.shared.send(["event": "finished", "id": id, "result": result])
                        }
                    }
                } catch {
                    // Cancelled by the app (`cancel`, or the same id asked again): it isn't
                    // waiting. Anything else, the engine stopping it too (the model was switched
                    // or unloaded mid-check), is said, so the panel never waits for ever.
                    if Task.isCancelled { return }
                    log("check \(id): \(error)")
                    // Whether the check itself failed (another try can help) or getting the model did.
                    Out.shared.send(["event": "failed", "id": id, "problem": encode(engine.problem(error, draft: text)),
                                     "checkFailed": error is RewriteError || error is CancellationError])
                }
                self.done(id, token: token)
            })

        case "cancel":
            if let id = req["id"] as? Int {
                checks[id]?.task.cancel()
                checks[id] = nil
            }

        case "prewarm":
            guard let m = mode(req["mode"]) else { return }
            let rw = await rewriter(req)
            Task { await rw.prewarm(mode: m) }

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

    func done(_ id: Int, token: Foundation.UUID) {
        if checks[id]?.token == token {
            checks[id] = nil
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
        Task { await brain.onState(state) }
    }
}
// Requests in order, each handed to the brain as it arrives; the brain answers when it can.
// On macOS, a raw Foundation Thread has no RunLoop to drain autoreleased Objective-C objects
// (e.g. from JSONSerialization), so each request runs inside its own autoreleasepool.
let processLine: (String) -> Void = { line in
    guard let data = line.data(using: .utf8),
          let req = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
        log("not JSON: \(line.prefix(80))")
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
    // The app went away: so does the brain. The engine lets go of its model first (an answer in
    // flight stops within one graph node, saved prompts finish writing), for at most 2 s.
    if engine.stopsBeforeExit {
        let unloaded = DispatchSemaphore(value: 0)
        Task {
            await engine.unload()
            unloaded.signal()
        }
        _ = unloaded.wait(timeout: .now() + 2)
    }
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
