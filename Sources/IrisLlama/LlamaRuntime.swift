// llama.cpp in the brain's own process (Phase 3): one model, one session, one worker thread,
// through Iris's C ABI (Sources/CIrisLlama/include/iris_llama.h). Replaces llama-server: no child
// process, no port, no HTTP; a check that is cancelled stops within one graph node; a tone's
// fixed prompt is saved at the exact token where the person's words begin.

import CIrisLlama
import Foundation
import IrisCore
#if os(Windows)
import WinSDK
#endif

// MARK: - The pin

/// llama.cpp as Iris pins it (scripts/llama/PIN; `LlamaPinTests` checks these match). A saved
/// state names the commit that wrote it and is never restored by another.
enum LlamaPin {
    static let tag = "b12110"
    static let commit = "cd959bae99ff4bed22bef2604f45241c09bbb8c8"
}

// MARK: - The backend

/// `iris_backend_init` and the log hook, once per process.
enum LlamaBackend {
    private static let lock = NSLock()
    private static let logWriteLock = NSLock()
    private nonisolated(unsafe) static var logInstalled = false

    /// Loads llama.cpp's CPU backend (on Windows, the best `ggml-cpu-<variant>.dll` for this CPU
    /// from the brain's own folder) and returns its description, e.g. "haswell: SSE3 … AVX2".
    /// The first success wins; later calls return the same description.
    static func initialize(forceVariant: String? = nil) throws -> String {
        installLogHook()
        let dir = libraryDirectory
        let force = forceVariant ?? defaultForcedVariant
        var desc = [CChar](repeating: 0, count: 512)
        let status = iris_backend_init(dir, force, &desc, desc.count)
        guard status == IRIS_OK else {
            throw LlamaError.unavailable(LlamaStatus.lastError(or: "llama.cpp's CPU backend didn't load"))
        }
        return String(cString: desc)
    }

    /// llama.cpp's warnings and errors go to stderr (the brain's log), never stdout (the JSON
    /// pipe). They carry no prompt text at WARN and above, but llama.cpp's own load errors name
    /// the model file's full path (on Windows, inside the person's user folder): paths are
    /// replaced with `<path>` before the line is written.
    static func installLogHook() {
        lock.lock()
        defer { lock.unlock() }
        guard !logInstalled else { return }
        logInstalled = true
        iris_set_log({ _, message, _ in
            guard let message else { return }
            let line = LlamaBackend.redactPaths(String(cString: message))
            guard !line.isEmpty else { return }
            LlamaBackend.writeStderr(Data(line.utf8))
        }, nil, IRIS_LOG_WARN)
    }

    static func writeStderr(_ data: Data) {
        logWriteLock.lock()
        FileHandle.standardError.write(data)
        logWriteLock.unlock()
    }

    /// `line` with every absolute path (`/…`, `C:\…`, `C:/…`, `\\server\…`) replaced by
    /// `<path>`: up to the closing quote when the path is quoted, else to the end of the line
    /// (llama.cpp puts paths last, and a path may contain spaces). Best effort, for the log only.
    static func redactPaths(_ line: String) -> String {
        let chars = Array(line)
        var out = ""
        var i = 0
        while i < chars.count {
            let previous: Character? = i > 0 ? chars[i - 1] : nil
            let atTokenStart = previous == nil || previous!.isWhitespace || previous == "'" || previous == "\""
                || previous == "(" || previous == "="
            if atTokenStart && startsPath(chars, at: i) {
                out += "<path>"
                if let quote = previous, quote == "'" || quote == "\"" {
                    var j = i
                    while j < chars.count && chars[j] != quote && chars[j] != "\n" { j += 1 }
                    i = j
                } else {
                    var j = i
                    while j < chars.count && chars[j] != "\n" { j += 1 }
                    i = j
                }
                continue
            }
            out.append(chars[i])
            i += 1
        }
        return out
    }

    private static func startsPath(_ c: [Character], at i: Int) -> Bool {
        func at(_ k: Int) -> Character? { k < c.count ? c[k] : nil }
        // /Users/…: a slash followed by a name and another slash.
        if c[i] == "/", let next = at(i + 1), next.isLetter || next.isNumber || next == "." || next == "_" {
            var k = i + 1
            while let ch = at(k), !ch.isWhitespace, ch != "'", ch != "\"" {
                if ch == "/" { return true }
                k += 1
            }
            return false
        }
        // C:\… or C:/…
        if c[i].isASCII, c[i].isLetter, at(i + 1) == ":", let sep = at(i + 2), sep == "\\" || sep == "/" { return true }
        // \\server\share
        if c[i] == "\\", at(i + 1) == "\\" { return true }
        return false
    }

    /// Where the DLLs are: IRIS_LLAMA_DIR, else the brain's own folder (Windows). Nil elsewhere:
    /// the Mac links llama.cpp statically into the shim's build (`dir` is ignored).
    static var libraryDirectory: String? {
        #if os(Windows)
        if let dir = ProcessInfo.processInfo.environment["IRIS_LLAMA_DIR"], !dir.isEmpty { return dir }
        return executableDirectory()
        #else
        return nil
        #endif
    }

    /// IRIS_LLAMA_VARIANT on Windows (e.g. "haswell", to try one CPU variant); nil elsewhere.
    static var defaultForcedVariant: String? {
        #if os(Windows)
        if let v = ProcessInfo.processInfo.environment["IRIS_LLAMA_VARIANT"], !v.isEmpty { return v }
        #endif
        return nil
    }

    #if os(Windows)
    /// The folder of iris-brain.exe, from the loader itself (never the current directory).
    static func executableDirectory() -> String? {
        var capacity: DWORD = 1024
        while capacity <= 32768 {
            var buffer = [WCHAR](repeating: 0, count: Int(capacity))
            let n = GetModuleFileNameW(nil, &buffer, capacity)
            if n == 0 { return nil }
            if n < capacity {
                let path = String(decoding: buffer[0 ..< Int(n)], as: UTF16.self)
                guard let cut = path.lastIndex(where: { $0 == "\\" || $0 == "/" }) else { return nil }
                return String(path[..<cut])
            }
            capacity *= 2
        }
        return nil
    }
    #endif
}

// MARK: - Status codes

enum LlamaStatus {
    /// The shim's sentence for the last failure on this thread. Read it in the same synchronous
    /// block as the failing call: it is per-thread, and an `await` can change threads.
    static func lastError(or fallback: String) -> String {
        guard let message = iris_last_error() else { return fallback }
        let text = String(cString: message)
        return text.isEmpty ? fallback : text
    }

    /// The session error for a status (`IRIS_OK` throws nothing).
    static func check(_ status: iris_status) throws {
        switch status {
        case IRIS_OK: return
        case IRIS_CANCELLED: throw LlamaSessionError.cancelled
        case IRIS_E_CONTEXT_FULL: throw LlamaSessionError.contextFull
        case IRIS_E_STATE: throw LlamaSessionError.stateError
        case IRIS_E_INVALID: throw LlamaSessionError.invalidArgument(lastError(or: "invalid arguments"))
        default: throw LlamaSessionError.decodeFailed(status)
        }
    }

    /// What a check's caller sees: a cancelled job is a `CancellationError`, a prompt too long
    /// for the context is the rewriter's own `tooLong`, the rest are the engine's errors (which
    /// `ProblemNote(llama:)` and the brain already know).
    static func publicError(_ error: Error) -> Error {
        switch error {
        case LlamaSessionError.cancelled: CancellationError()
        case LlamaSessionError.contextFull: RewriteError.tooLong(limit: Rewriter.maxInputCharacters)
        case LlamaSessionError.decodeFailed(let code): LlamaError.decodeFailed(code)
        case LlamaSessionError.stateError: LlamaError.decodeFailed(IRIS_E_STATE)
        case LlamaSessionError.invalidArgument: LlamaError.decodeFailed(IRIS_E_INVALID)
        default: error
        }
    }
}

// MARK: - The session

/// `LlamaTokenSession` over the shim: a model and its one session, used only on the worker
/// thread. `cancel` is the running job's token, handed to every decode.
final class CLLamaTokenSession: LlamaTokenSession {
    let model: OpaquePointer
    let session: OpaquePointer
    var cancel: CancelToken?
    var restoreFailed = false
    let nCtx: Int
    let nVocab: Int
    let supportsVerify: Bool

    init(model: OpaquePointer, session: OpaquePointer, nCtx: Int) {
        self.model = model
        self.session = session
        self.nCtx = nCtx
        var info = iris_model_info()
        iris_model_get_info(model, &info)
        nVocab = Int(info.n_vocab)
        supportsVerify = iris_session_rollback_kind(session) != IRIS_ROLLBACK_UNSUPPORTED
    }

    var nPast: Int { Int(iris_session_n_past(session)) }
    var isDirty: Bool { iris_session_is_dirty(session) }
    var isCancelled: Bool { cancel?.isFired ?? false }

    func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
        try Self.tokenize(model: model, text, addSpecial: addSpecial, parseSpecial: parseSpecial)
    }

    /// `iris_tokenize`, asking again with the size it says it needs.
    static func tokenize(model: OpaquePointer, _ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
        let bytes = Array(text.utf8)
        guard bytes.count <= Int(Int32.max) else { throw LlamaSessionError.invalidArgument("text too long") }
        // A token is at least one byte, plus BOS/EOS: this is enough the first time.
        var capacity = min(bytes.count + 8, Int(Int32.max))
        for _ in 0 ..< 2 {
            var out = [Int32](repeating: 0, count: capacity)
            let n = bytes.withUnsafeBufferPointer { utf8 in
                utf8.withMemoryRebound(to: CChar.self) { chars in
                    iris_tokenize(
                        model, chars.baseAddress, Int32(bytes.count), addSpecial, parseSpecial, &out,
                        Int32(clamping: capacity))
                }
            }
            if n == Int32.min {
                throw LlamaSessionError.invalidArgument(LlamaStatus.lastError(or: "couldn't tokenize"))
            }
            if n >= 0 { return Array(out.prefix(Int(n))) }
            capacity = Int(-n)
        }
        throw LlamaSessionError.invalidArgument("tokenizer size changed between calls")
    }

    func tokenBytes(_ token: Int32) -> [UInt8] {
        var capacity = 32
        for _ in 0 ..< 2 {
            var buffer = [CChar](repeating: 0, count: capacity)
            let n = iris_token_bytes(model, token, &buffer, Int32(capacity))
            if n == Int32.min { return [] }
            if n >= 0 { return buffer.prefix(Int(n)).map { UInt8(bitPattern: $0) } }
            capacity = Int(-n)
        }
        return []
    }

    func isEOG(_ token: Int32) -> Bool { iris_token_is_eog(model, token) }
    func isControl(_ token: Int32) -> Bool { iris_token_is_control(model, token) }

    func clear() throws { try LlamaStatus.check(iris_session_clear(session)) }

    func restore(snapshot: Data, nPast: Int) throws {
        guard !snapshot.isEmpty, let past = Int32(exactly: nPast) else {
            restoreFailed = true
            throw LlamaSessionError.stateError
        }
        let status = snapshot.withUnsafeBytes { raw in
            iris_session_restore(session, raw.bindMemory(to: UInt8.self).baseAddress, raw.count, past)
        }
        if status != IRIS_OK { restoreFailed = true }
        try LlamaStatus.check(status)
    }

    func snapshot() throws -> Data {
        let size = iris_session_snapshot_size(session)
        guard size > 0 else { throw LlamaSessionError.stateError }
        var data = Data(count: size)
        var written = 0
        let status = data.withUnsafeMutableBytes { raw in
            iris_session_snapshot(session, raw.bindMemory(to: UInt8.self).baseAddress, size, &written)
        }
        try LlamaStatus.check(status)
        guard written > 0, written <= size else { throw LlamaSessionError.stateError }
        data.count = written
        return data
    }

    func setSampling(
        temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]
    ) throws {
        let biases = logitBiases.map { iris_bias(token: $0.0, bias: $0.1) }
        let status = biases.withUnsafeBufferPointer { buffer in
            var params = iris_sampling(
                temperature: temperature, top_p: topP, min_p: minP, top_k: Int32(clamping: topK), seed: seed,
                biases: buffer.baseAddress, n_biases: Int32(buffer.count))
            return iris_session_set_sampling(session, &params)
        }
        try LlamaStatus.check(status)
    }

    func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
        guard let count = Int32(exactly: tokens.count) else { throw LlamaSessionError.contextFull }
        var next: Int32 = 0
        let status = tokens.withUnsafeBufferPointer { toks in
            if sampleNext {
                return iris_session_prefill(session, toks.baseAddress, count, cancel?.raw, &next)
            }
            return iris_session_prefill(session, toks.baseAddress, count, cancel?.raw, nil)
        }
        try LlamaStatus.check(status)
        return sampleNext ? next : nil
    }

    func step(_ token: Int32) throws -> Int32 {
        var next: Int32 = 0
        try LlamaStatus.check(iris_session_step(session, token, cancel?.raw, &next))
        return next
    }

    func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) {
        guard let n = Int32(exactly: drafts.count), n >= 1 else {
            throw LlamaSessionError.invalidArgument("an empty draft")
        }
        var targets = [Int32](repeating: 0, count: drafts.count + 1)
        var accepted: Int32 = 0
        let status = drafts.withUnsafeBufferPointer { d in
            iris_session_verify(session, y, d.baseAddress, n, cancel?.raw, &targets, &accepted)
        }
        // A refused rollback leaves the session dirty (iris_llama.h): `stateError`, and the
        // driver gives up on the request rather than guessing ahead on an unknown sequence.
        try LlamaStatus.check(status)
        return (targets, Int(accepted))
    }
}

// MARK: - Shutdown's view of the session

/// The live session pointer, for `iris_session_request_shutdown` from any thread. Published after
/// the session exists; taken (under the same lock) by teardown before it frees anything, so the
/// hook never touches a freed session.
final class SessionHandle: @unchecked Sendable {
    private let lock = NSLock()
    private var session: OpaquePointer?

    func publish(_ session: OpaquePointer) {
        lock.lock()
        self.session = session
        lock.unlock()
    }

    /// Every decode on the session, in flight or later, returns `IRIS_CANCELLED` within one graph
    /// node. Nothing yet (a load in flight, whose own token covers it): nothing to do.
    func requestShutdown() {
        lock.lock()
        if let session { iris_session_request_shutdown(session) }
        lock.unlock()
    }

    func take() -> OpaquePointer? {
        lock.lock()
        defer { lock.unlock() }
        let s = session
        session = nil
        return s
    }
}

// MARK: - Safe mode

/// A file written just before a model is loaded and removed right after: one found at startup
/// for the same model means the last load with weight repacking crashed the brain, so this load
/// skips repacking (`repack = false`), and the brain doesn't crash on every launch.
struct LoadingBreadcrumb {
    let url: URL

    init(modelsDirectory: URL) {
        url = modelsDirectory.appendingPathComponent("loading.breadcrumb")
    }

    /// Whether the last load of `model` started with repacking and never finished.
    func crashedWithRepack(model: String) -> Bool {
        guard let text = try? String(contentsOf: url, encoding: .utf8) else { return false }
        let lines = Set(text.split(whereSeparator: \.isNewline).map(String.init))
        return lines.contains("model=\(model)") && lines.contains("repack=1")
    }

    func write(model: String, repack: Bool) {
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? Data("model=\(model)\nrepack=\(repack ? 1 : 0)\n".utf8).write(to: url, options: .atomic)
    }

    func clear() { try? FileManager.default.removeItem(at: url) }
}

// MARK: - The runtime

/// What the worker thread owns.
struct LlamaWorkerState {
    var model: OpaquePointer?
    var session: CLLamaTokenSession?
    /// Prefix plans by cache key (nil inside: that prompt has no fixed part worth saving).
    var plans: [String: LlamaPrefixPlan?] = [:]
    /// Saved prefix states in memory, by `cacheKey#prefixSHA`.
    var ram = SnapshotLRUCache<String>(maxBytes: 0)
    /// Most draft tokens to verify at once, set by the warm-up's measured speeds.
    var maxDraft = LlamaContextPlan.defaultMaxDraftCap
    /// GGUF `general.sampling.top_k` read from the model, falling back to `family.defaultTopK`.
    var defaultTopK = LlamaModelFamily.qwen35.defaultTopK
    /// The last answer's counts (what the log line says), for tests.
    var lastStats: LlamaGenerationStats?
}

/// One loaded model and its session, on its own worker thread.
final class LlamaRuntime: @unchecked Sendable {
    let model: LlamaModel
    let family: LlamaModelFamily
    let budget: LlamaBudget
    let plan: LlamaContextPlan
    /// "<variant>: <features>" of the CPU backend in use (set once, before `start` returns).
    private(set) var backend = ""
    let store: PrefixSnapshotStore
    private let worker: InferenceWorker<LlamaWorkerState>
    private let handle: SessionHandle
    private let modelSHA256: String

    /// Most prefix plans remembered; more distinct prompts than this start the memo afresh.
    private static let maxPlans = 64
    /// A warm-up a check preempted is queued again (behind it) this many times.
    private static let warmUpAttempts = 3

    private init(model: LlamaModel, budget: LlamaBudget, plan: LlamaContextPlan, modelsDirectory: URL) {
        self.model = model
        family = model.family
        self.budget = budget
        self.plan = plan
        modelSHA256 = model.sha256
        store = PrefixSnapshotStore(
            modelsDirectory: modelsDirectory, model: model.rawValue, modelSHA256: model.sha256,
            kvType: plan.kvType, rollback: plan.rollback, llamaCommit: LlamaPin.commit)
        let handle = SessionHandle()
        self.handle = handle
        var state = LlamaWorkerState()
        state.ram = SnapshotLRUCache<String>(maxBytes: plan.snapshotRamBytes)
        state.defaultTopK = model.family.defaultTopK
        worker = InferenceWorker(
            name: "iris.llama.worker", state: state,
            onShutdown: { handle.requestShutdown() },
            teardown: { state in
                state.ram.clear()
                state.plans.removeAll()
                let session = handle.take()
                state.session = nil
                if let session { iris_session_free(session) }
                if let model = state.model { iris_model_free(model) }
                state.model = nil
            })
    }

    /// Loads `model` from `file` with a session sized by `budget`, then warms it up in the
    /// background. Cancelling the calling task stops the load. Throws `CancellationError`,
    /// `LlamaError.unavailable` (no llama.cpp, or its libraries didn't load) or
    /// `LlamaError.loadFailed`.
    static func start(
        model: LlamaModel, budget: LlamaBudget, file: URL? = nil, modelsDirectory: URL = LlamaEngine.modelsDirectory
    ) async throws -> LlamaRuntime {
        let plan = LlamaContextPlan.make(budget: budget, family: model.family)
        let breadcrumb = LoadingBreadcrumb(modelsDirectory: modelsDirectory)
        let safeMode = breadcrumb.crashedWithRepack(model: model.rawValue)
        let repack = plan.repack && !safeMode
        if safeMode { stderrLog("llama: the last load of \(model.rawValue) didn't finish; loading without repacking") }

        let runtime = LlamaRuntime(model: model, budget: budget, plan: plan, modelsDirectory: modelsDirectory)
        runtime.store.prepare()
        let path = (file ?? model.file).path
        let handle = runtime.handle
        do {
            // On the worker, not this task's thread: on Windows the backend loads its DLLs and
            // scores every CPU variant. Urgent: nothing may preempt the load (only warm-ups and
            // prewarms give way).
            runtime.backend = try await runtime.worker.run(priority: .urgent) { state, token in
                let backend = try LlamaBackend.initialize()
                breadcrumb.write(model: model.rawValue, repack: repack)
                defer { breadcrumb.clear() }
                try Self.load(path: path, repack: repack, plan: plan, token: token, into: &state, handle: handle)
                return backend
            }
        } catch {
            await runtime.shutdown()
            throw error
        }
        stderrLog("llama: \(model.rawValue) ready on \(runtime.backend) (n_ctx \(plan.nCtx), n_ubatch \(plan.nUBatch), "
            + "kv \(plan.kvType), repack \(repack))")
        runtime.warmUp()
        return runtime
    }

    /// Worker thread: the model, its session, and the session's publication for shutdown.
    private static func load(
        path: String, repack: Bool, plan: LlamaContextPlan, token: CancelToken, into state: inout LlamaWorkerState,
        handle: SessionHandle
    ) throws {
        var loaded: OpaquePointer?
        let status = path.withCString { cPath in
            var params = iris_model_params(path: cPath, repack: repack, vocab_only: false, cancel: token.raw)
            return iris_model_load(&params, &loaded)
        }
        guard status == IRIS_OK, let model = loaded else {
            let message = LlamaStatus.lastError(or: "couldn't load the model")
            if status == IRIS_CANCELLED { throw CancellationError() }
            if status == IRIS_E_UNAVAILABLE { throw LlamaError.unavailable(message) }
            throw LlamaError.loadFailed(message)
        }
        var info = iris_model_info()
        iris_model_get_info(model, &info)
        let arch = withUnsafeBytes(of: info.arch) { raw in
            String(decoding: raw.prefix { $0 != 0 }, as: UTF8.self)
        }
        let template = withUnsafeBytes(of: info.template_sha256) { Array($0) }
        // The model files are pinned by their whole SHA-256 (`LlamaModel.sha256`, checked on
        // download), so their chat templates can't drift; the hash is logged for the record.
        stderrLog("llama: model \(arch), \(info.n_layer) layers, vocab \(info.n_vocab), template sha256 "
            + IrisSHA256.hex(template).prefix(16))

        var params = iris_session_params(
            n_ctx: UInt32(clamping: plan.nCtx), n_ubatch: UInt32(clamping: plan.nUBatch),
            n_outputs_max: UInt32(clamping: plan.nOutputsMax), n_threads: 0, n_threads_batch: 0,
            kv_type: plan.kvType.rawValue, n_rs_seq: UInt32(clamping: plan.nRsSeq), keep_logits: false)
        var created: OpaquePointer?
        let sessionStatus = iris_session_new(model, &params, &created)
        guard sessionStatus == IRIS_OK, let session = created else {
            let message = LlamaStatus.lastError(or: "couldn't set up the model's memory")
            iris_model_free(model)
            if sessionStatus == IRIS_CANCELLED { throw CancellationError() }
            throw LlamaError.loadFailed(message)
        }
        state.model = model
        state.session = CLLamaTokenSession(model: model, session: session, nCtx: plan.nCtx)
        if info.default_top_k > 0 { state.defaultTopK = Int(info.default_top_k) }
        handle.publish(session)
    }

    // MARK: Warm-up

    /// Pages the weights in and measures this machine's speeds (in the background: a check
    /// preempts it), then sizes prompt lookup's drafts to them. The model is usually loaded for a
    /// check that preempts the first try at once, so a preempted warm-up queues again behind it.
    private func warmUp(attempt: Int = 1) {
        let maxDraftCap = plan.maxDraftCap
        let worker = self.worker
        Task.detached(priority: .utility) { [weak self] in
            do {
                let preempted = try await worker.run(priority: .background) { state, token -> Bool in
                    guard let session = state.session else { return false }
                    var rates = iris_rates()
                    let status = iris_session_warmup(session.session, token.raw, &rates)
                    guard status == IRIS_OK else {
                        if status != IRIS_CANCELLED {
                            stderrLog("llama: warm-up failed (\(status)): " + LlamaStatus.lastError(or: ""))
                        }
                        return status == IRIS_CANCELLED
                    }
                    state.maxDraft = LlamaContextPlan.adaptiveMaxDraft(
                        prefillTokPerSec: rates.prefill_tok_s, decodeTokPerSec: rates.decode_tok_s,
                        maxDraft: maxDraftCap)
                    stderrLog(String(
                        format: "llama: warm-up %.0f tok/s prefill, %.1f tok/s decode, drafts up to %d",
                        rates.prefill_tok_s, rates.decode_tok_s, Int32(clamping: state.maxDraft)))
                    return false
                }
                if preempted, attempt < Self.warmUpAttempts, let self, self.isAlive {
                    self.warmUp(attempt: attempt + 1)
                }
            } catch {
                // Preempted before it started, or unloaded: the defaults stand.
                if !worker.isClosing, attempt < Self.warmUpAttempts, let self { self.warmUp(attempt: attempt + 1) }
            }
        }
    }

    // MARK: Prefix states

    private func metadata(for prefix: LlamaPrefixPlan) -> LlamaSnapshotMetadata {
        LlamaSnapshotMetadata(
            abiVersion: IRIS_LLAMA_ABI, llamaCommit: LlamaPin.commit, modelSHA256: modelSHA256,
            context: plan, prefix: prefix)
    }

    private static func ramKey(_ cacheKey: String, _ prefix: LlamaPrefixPlan) -> String {
        cacheKey + "#" + IrisSHA256.hex(prefix.prefixSHA256)
    }

    /// The prefix plan for `cacheKey`, worked out once per key from these turns.
    private func prefixPlan(
        _ turns: [PromptTurn], cacheKey: String, session: CLLamaTokenSession, state: inout LlamaWorkerState
    ) throws -> LlamaPrefixPlan? {
        if let known = state.plans[cacheKey] { return known }
        let made = try LlamaPrefixPlanner.plan(turns: turns, family: family) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        }
        if state.plans.count >= Self.maxPlans { state.plans.removeAll() }
        state.plans[cacheKey] = .some(made)
        return made
    }

    /// The saved state for this prefix: memory first, then disk (kept in memory once read).
    private func savedState(
        cacheKey: String, prefix: LlamaPrefixPlan, state: inout LlamaWorkerState
    ) -> Data? {
        let key = Self.ramKey(cacheKey, prefix)
        if let blob = state.ram.get(key) { return blob }
        guard let blob = store.load(key: cacheKey, expected: metadata(for: prefix)) else { return nil }
        state.ram.put(key, blob)
        return blob
    }

    private func keep(_ blob: Data, cacheKey: String, prefix: LlamaPrefixPlan, state: inout LlamaWorkerState) {
        state.ram.put(Self.ramKey(cacheKey, prefix), blob)
        store.save(key: cacheKey, metadata: metadata(for: prefix), blob: blob)
    }

    // MARK: Requests

    /// Reads the fixed part of a prompt ahead of the request that needs it, and keeps its state
    /// in memory and on disk. Gives way to any check. The turns' last message is the rewriter's
    /// stand-in ("x"), and the plan holds none of it whatever it is.
    func prewarm(turns: [PromptTurn], cacheKey: String) async {
        do {
            try await worker.run(priority: .background) { [self] state, token in
                guard let session = state.session else { return }
                session.cancel = token
                defer { session.cancel = nil }
                guard let prefix = try prefixPlan(turns, cacheKey: cacheKey, session: session, state: &state) else {
                    return
                }
                if savedState(cacheKey: cacheKey, prefix: prefix, state: &state) != nil { return }
                let blob = try LlamaGenerationDriver.prewarmPrefix(
                    session: session, turns: turns, family: family, plan: prefix)
                keep(blob, cacheKey: cacheKey, prefix: prefix, state: &state)
            }
        } catch {
            if !(error is CancellationError), error as? LlamaSessionError != .cancelled {
                stderrLog("llama: prewarm: \(LlamaStatus.publicError(error))")
            }
        }
    }

    /// One answer, streamed. Cancelling (ending the stream) stops the decode within one graph node.
    func stream(
        turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?, logitBiases: [(Int, Float)],
        sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        worker.stream(priority: .urgent) { [self] state, token, yield in
            do {
                try generate(
                    state: &state, token: token, turns: turns, temperature: temperature, maxTokens: maxTokens,
                    cacheKey: cacheKey, logitBiases: logitBiases, sectionTokenId: sectionTokenId, yield: yield)
            } catch {
                throw LlamaStatus.publicError(error)
            }
        }
    }

    private func generate(
        state: inout LlamaWorkerState, token: CancelToken, turns: [PromptTurn], temperature: Float, maxTokens: Int,
        cacheKey: String?, logitBiases: [(Int, Float)], sectionTokenId: Int?,
        yield: (TextStreamEvent) -> Void
    ) throws {
        guard let session = state.session else { throw LlamaError.unavailable("no model loaded") }
        session.cancel = token
        session.restoreFailed = false
        defer { session.cancel = nil }

        // A plan that can't be made only costs the saved state: the prompt is read whole.
        var prefix: LlamaPrefixPlan?
        var existing: Data?
        if let cacheKey {
            prefix = try? prefixPlan(turns, cacheKey: cacheKey, session: session, state: &state)
            if let prefix { existing = savedState(cacheKey: cacheKey, prefix: prefix, state: &state) }
        }
        var captured: Data?
        defer {
            // Taken at the exact end of the fixed prefix, before any of the draft was read: kept
            // even when the answer itself was then cancelled.
            if let captured, let cacheKey, let prefix {
                keep(captured, cacheKey: cacheKey, prefix: prefix, state: &state)
            } else if session.restoreFailed, existing != nil, let cacheKey, let prefix {
                // Refused on restore and not replaced (even if cancelled before recapturing):
                // forget the stale snapshot everywhere so the next request refills cleanly.
                state.ram.remove(Self.ramKey(cacheKey, prefix))
                store.remove(key: cacheKey)
            }
        }
        let request = LlamaGenerationRequest(
            turns: turns, family: family, temperature: temperature, maxTokens: maxTokens, cacheKey: cacheKey,
            logitBiases: logitBiases, sectionTokenId: sectionTokenId, defaultTopK: state.defaultTopK,
            pldEnabled: plan.pldEnabled, maxDraft: state.maxDraft)
        let started = ProcessInfo.processInfo.systemUptime
        let stats = try LlamaGenerationDriver.generate(
            session: session, request: request, prefixPlan: prefix, existingSnapshot: existing,
            onCapturedSnapshot: prefix == nil ? nil : { captured = $0 }, onEvent: yield)
        state.lastStats = stats
        let ms = Int((ProcessInfo.processInfo.systemUptime - started) * 1000)
        // Counts only: never a word of the prompt or the answer.
        stderrLog("llama: \(ms) ms, prompt \(stats.promptTokens) (prefix \(stats.prefixTokens), "
            + "\(stats.snapshotHit ? "restored" : stats.snapshotCaptured ? "saved" : "read")), "
            + "wrote \(stats.emittedTokens), lookup \(stats.pldAccepted)/\(stats.pldDrafted) in \(stats.pldRounds)"
            + (stats.pldPassthroughReason.map { " (\($0))" } ?? ""))
    }

    // MARK: Lifecycle

    /// The last finished answer's counts. A background job, so it never counts as a check.
    func lastGenerationStats() async throws -> LlamaGenerationStats? {
        try await worker.run(priority: .background) { state, _ in state.lastStats }
    }

    /// No check queued or running, and none ended in the last two seconds.
    func isQuiet() -> Bool { worker.isQuiet(idleFor: 2) }

    /// Loaded and not shutting down.
    var isAlive: Bool { !worker.isClosing }

    /// Aborts any decode in flight, frees the session and the model on the worker thread, and
    /// waits for pending disk writes: after it returns, the model file and the prefix folder
    /// can be deleted.
    func shutdown() async {
        await worker.shutdown()
        await store.drain()
    }

    // MARK: Self-test

    /// The shim's ABI, the CPU backend and (with `modelPath`) a tokenizer-only load of a model
    /// file, all on a thread of their own.
    static func selftest(forceVariant: String?, modelPath: String?) async -> LlamaSelftest {
        let abi = Int(iris_abi_version())
        let hasLlama = iris_has_llama() != 0
        // The ABI first: a shim from another build may not even agree on the structs below.
        guard abi == Int(IRIS_LLAMA_ABI) else {
            return LlamaSelftest(ok: false, abi: abi, hasLlama: hasLlama, backend: "",
                                 error: "the llama.cpp shim's ABI is \(abi), Iris expects \(IRIS_LLAMA_ABI)")
        }
        let worker = InferenceWorker<Void>(name: "iris.llama.selftest", state: ())
        var backend = ""
        let result: LlamaSelftest
        do {
            backend = try await worker.run { _, _ in try LlamaBackend.initialize(forceVariant: forceVariant) }
            if let modelPath {
                try await worker.run { _, token in try Self.tokenizerSmokeTest(path: modelPath, token: token) }
            }
            result = LlamaSelftest(ok: true, abi: abi, hasLlama: hasLlama, backend: backend, error: nil)
        } catch {
            let message: String = switch error {
            case LlamaError.unavailable(let m), LlamaError.loadFailed(let m): m
            case LlamaSessionError.invalidArgument(let m): m
            default: String(describing: error)
            }
            result = LlamaSelftest(ok: false, abi: abi, hasLlama: hasLlama, backend: backend, error: message)
        }
        await worker.shutdown()
        return result
    }

    /// Worker thread: loads only the tokenizer of the file at `path` and tokenizes a sentence.
    private static func tokenizerSmokeTest(path: String, token: CancelToken) throws {
        var loaded: OpaquePointer?
        let status = path.withCString { cPath in
            var params = iris_model_params(path: cPath, repack: false, vocab_only: true, cancel: token.raw)
            return iris_model_load(&params, &loaded)
        }
        guard status == IRIS_OK, let model = loaded else {
            throw LlamaError.loadFailed(LlamaStatus.lastError(or: "couldn't read the model file"))
        }
        defer { iris_model_free(model) }
        let tokens = try CLLamaTokenSession.tokenize(
            model: model, "Iris checks this sentence.", addSpecial: true, parseSpecial: true)
        guard !tokens.isEmpty else { throw LlamaError.loadFailed("the model's tokenizer returned nothing") }
    }
}

/// What `LlamaEngine.selftest` found (the brain's `selftest` request).
public struct LlamaSelftest: Equatable, Sendable {
    /// Everything checked works.
    public let ok: Bool
    /// `iris_abi_version()` of the shim in this build.
    public let abi: Int
    /// The shim was built with llama.cpp.
    public let hasLlama: Bool
    /// "<variant>: <features>" of the CPU backend, or "" when it didn't load.
    public let backend: String
    /// What went wrong, in the shim's words (never a path or prompt text), or nil.
    public let error: String?

    public init(ok: Bool, abi: Int, hasLlama: Bool, backend: String, error: String?) {
        self.ok = ok
        self.abi = abi
        self.hasLlama = hasLlama
        self.backend = backend
        self.error = error
    }
}

/// One line on the brain's log (stderr).
func stderrLog(_ line: String) {
    LlamaBackend.writeStderr(Data((line + "\n").utf8))
}
