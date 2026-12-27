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

    /// The usable hardware Vulkan GPU registered by `initialize()` (with live free VRAM), or nil.
    static func gpuDevice() -> LlamaGpuDevice? {
        var info = iris_gpu_info()
        iris_backend_gpu_info(&info)
        guard info.available, let kind = LlamaGpuKind(rawValue: info.kind), kind != .none else { return nil }
        let name = withUnsafeBytes(of: info.name) { raw in
            String(decoding: raw.prefix { $0 != 0 }, as: UTF8.self)
        }
        let desc = withUnsafeBytes(of: info.desc) { raw in
            String(decoding: raw.prefix { $0 != 0 }, as: UTF8.self)
        }
        return LlamaGpuDevice(
            kind: kind, vramFreeBytes: info.vram_free, vramTotalBytes: info.vram_total,
            name: name, description: desc)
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

    /// Where the DLLs are: IRIS_LLAMA_DIR, else the brain's own folder (Windows). On Linux only
    /// IRIS_LLAMA_DIR says (the GPU check, scripts/gpu-check.sh). Nil on the Mac:
    /// the Mac links llama.cpp statically into the shim's build (`dir` is ignored).
    static var libraryDirectory: String? {
        #if os(macOS)
        return nil
        #else
        if let dir = ProcessInfo.processInfo.environment["IRIS_LLAMA_DIR"], !dir.isEmpty { return dir }
        #if os(Windows)
        return executableDirectory()
        #else
        return nil
        #endif
        #endif
    }

    /// IRIS_LLAMA_VARIANT on Windows (e.g. "haswell", to try one CPU variant); nil elsewhere.
    static var defaultForcedVariant: String? {
        #if !os(macOS)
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
        case LlamaSessionError.contextFull, LlamaSessionError.contextNeedsExpansion:
            RewriteError.tooLong(limit: Rewriter.maxInputCharacters)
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
    let supportsPrefixTrim: Bool
    let prefixSlotCount: Int

    init(model: OpaquePointer, session: OpaquePointer, nCtx: Int) {
        self.model = model
        self.session = session
        self.nCtx = nCtx
        var info = iris_model_info()
        iris_model_get_info(model, &info)
        nVocab = Int(info.n_vocab)
        let rollback = iris_session_rollback_kind(session)
        supportsVerify = rollback != IRIS_ROLLBACK_UNSUPPORTED
        supportsPrefixTrim = rollback == IRIS_ROLLBACK_ATTN
        prefixSlotCount = max(0, Int(iris_session_prefix_slots(session)))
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

    /// Reads and writes with the model's add-on from now on, or without. True when that is a change:
    /// the sequence is empty then.
    func useAddon(_ on: Bool) throws -> Bool {
        guard iris_session_uses_addon(session) != on else { return false }
        try LlamaStatus.check(iris_session_use_addon(session, on))
        return true
    }

    func trim(to nKeep: Int) throws -> Bool {
        guard let keep = Int32(exactly: nKeep), keep >= 0 else { return false }
        return iris_session_trim(session, keep) == IRIS_OK
    }

    func savePrefixSlot(_ slot: Int) -> Bool {
        guard let id = Int32(exactly: slot), id >= 1 else { return false }
        return iris_session_slot_save(session, id) == IRIS_OK
    }

    func loadPrefixSlot(_ slot: Int, nPast: Int) -> Bool {
        guard let id = Int32(exactly: slot), id >= 1, let past = Int32(exactly: nPast), past > 0 else { return false }
        return iris_session_slot_load(session, id, past) == IRIS_OK
    }

    func clearPrefixSlot(_ slot: Int) {
        guard let id = Int32(exactly: slot), id >= 1 else { return }
        _ = iris_session_slot_clear(session, id)
    }

    func snapshotSlot(_ slot: Int) throws -> Data {
        guard let id = Int32(exactly: slot), id >= 1 else { throw LlamaSessionError.stateError }
        let size = iris_session_slot_snapshot_size(session, id)
        guard size > 0 else { throw LlamaSessionError.stateError }
        var data = Data(count: size)
        var written = 0
        let status = data.withUnsafeMutableBytes { raw in
            iris_session_slot_snapshot(session, id, raw.bindMemory(to: UInt8.self).baseAddress, size, &written)
        }
        try LlamaStatus.check(status)
        guard written > 0, written <= size else { throw LlamaSessionError.stateError }
        data.count = written
        return data
    }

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

/// A file written just before a model is loaded and removed right after (including a 1-token
/// Vulkan smoke check when GPU offload is active): one found by the next load means the helper went
/// away in between. The same model is then loaded once without repacking. What it says about the
/// graphics card is `LlamaCardMemory`'s to judge, whichever model comes next.
struct LoadingBreadcrumb {
    let modelsDirectory: URL
    let url: URL

    init(modelsDirectory: URL) {
        self.modelsDirectory = modelsDirectory
        url = modelsDirectory.appendingPathComponent("loading.breadcrumb")
    }

    func read() -> LlamaLoadMark? {
        (try? String(contentsOf: url, encoding: .utf8)).flatMap(LlamaLoadMark.init(text:)) // dropped: no file, nothing went wrong
    }

    /// Whether the last load of `model` started with repacking and never finished.
    func crashedWithRepack(model: String) -> Bool {
        guard let mark = read() else { return false }
        return mark.model == model && mark.repack
    }

    /// `card`: the graphics card it loads on, nil for the processor. `preparing`: it has loaded, and
    /// the card is being prepared with this many sessions side by side. `addon`: the add-on it has.
    /// False when it couldn't be written (a full disk): the file is then as it was before.
    @discardableResult
    func write(
        model: String, repack: Bool, card: String? = nil, preparing: Int? = nil, commit: String = LlamaPin.commit,
        addon: String? = nil
    ) -> Bool {
        let mark = LlamaLoadMark(
            model: model, repack: repack, gpu: card != nil && preparing == nil, commit: commit,
            id: card == nil ? nil : String(UUID().uuidString.prefix(8)), card: card, preparing: preparing,
            pid: Self.pid, addon: addon)
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true) // dropped: writing says so
        do { try Data(mark.text.utf8).write(to: url, options: .atomic) } catch { return false }
        return true
    }

    /// The load goes on without its add-on: what happens from here on isn't held against that.
    func dropAddon() {
        guard var mark = read(), mark.addon != nil else { return }
        mark.addon = nil
        try? Data(mark.text.utf8).write(to: url, options: .atomic) // dropped: then the add-on gets the blame, and is left out once
    }

    /// Loads with this add-on (and this llama.cpp) that didn't finish, one after the other. A PC that
    /// was switched off in the middle of one looks just like a crash, so once isn't enough to give it up.
    private func addonStrikesURL(sha256: String, commit: String) -> URL {
        modelsDirectory.appendingPathComponent("addon-\(sha256.prefix(8))-\(commit.prefix(8)).strikes")
    }
    static let mostAddonStrikes = 2

    func addonStrikes(sha256: String, commit: String = LlamaPin.commit) -> Int {
        // dropped: no file, no strikes
        let text = try? String(contentsOf: addonStrikesURL(sha256: sha256, commit: commit), encoding: .utf8)
        return max(0, text.flatMap { Int($0.trimmingCharacters(in: .whitespacesAndNewlines)) } ?? 0)
    }

    /// False when it couldn't be kept.
    @discardableResult
    func setAddonStrikes(_ count: Int, sha256: String, commit: String = LlamaPin.commit) -> Bool {
        let file = addonStrikesURL(sha256: sha256, commit: commit)
        guard count > 0 else { try? FileManager.default.removeItem(at: file); return true } // dropped: the next load that finishes tries again
        try? FileManager.default.createDirectory(at: modelsDirectory, withIntermediateDirectories: true) // dropped: writing says so
        do { try Data("\(min(count, 99))\n".utf8).write(to: file, options: .atomic) } catch { return false }
        return true
    }

    /// That has happened `mostAddonStrikes` times in a row: it isn't loaded any more.
    func hasGivenUp(addon sha256: String) -> Bool { addonStrikes(sha256: sha256) >= Self.mostAddonStrikes }

    func clear() { try? FileManager.default.removeItem(at: url) }

    /// This helper's process id, in every mark it writes.
    static let pid = Int(ProcessInfo.processInfo.processIdentifier)
}

// MARK: - Warm-up speed cache

/// Persists measured `(prefill_tok_s, decode_tok_s, max_draft)` per model + backend fingerprint
/// so subsequent launches skip the synthetic warm-up pass and start with tuned PLD immediately.
struct WarmupCache: Sendable {
    struct Entry: Equatable, Sendable {
        let prefillTokPerSec: Double
        let decodeTokPerSec: Double
        let maxDraft: Int
    }

    let modelsDirectory: URL

    /// First word of every cache file. Raise it whenever a change moves decode or prefill speed
    /// on the same backend fingerprint, so rates measured before it are measured again instead of
    /// sizing drafts for a machine that no longer exists. `v1` rates were taken while Windows
    /// put its worker threads to sleep between tokens (decode read about 5x too slow).
    static let formatVersion = "v2"

    static func backendHash(
        backend: String, usingGPU: Bool, gpuLayers: Int, kvType: LlamaKVType,
        repack: Bool, commit: String = LlamaPin.commit
    ) -> String {
        let raw = "\(commit)|\(backend)|gpu=\(usingGPU ? 1 : 0)|layers=\(gpuLayers)|kv=\(kvType.rawValue)|repack=\(repack ? 1 : 0)"
        return String(IrisSHA256.hex(IrisSHA256.hash(Array(raw.utf8))).prefix(8))
    }

    func url(modelSHA256: String, backendKey: String) -> URL {
        let sha8 = String(modelSHA256.prefix(8))
        return modelsDirectory.appendingPathComponent("warmup-\(sha8)-\(backendKey).txt")
    }

    func load(modelSHA256: String, backendKey: String) -> Entry? {
        let file = url(modelSHA256: modelSHA256, backendKey: backendKey)
        guard let text = try? String(contentsOf: file, encoding: .utf8) else { return nil }
        let parts = text.split(whereSeparator: \.isWhitespace)
        guard parts.count >= 4, parts[0] == Self.formatVersion,
              let prefill = Double(parts[1]), prefill.isFinite, prefill > 0,
              let decode = Double(parts[2]), decode.isFinite, decode > 0,
              let draft = Int(parts[3]), draft >= 2, draft <= 64
        else { return nil }
        return Entry(prefillTokPerSec: prefill, decodeTokPerSec: decode, maxDraft: draft)
    }

    func save(modelSHA256: String, backendKey: String, entry: Entry) {
        let file = url(modelSHA256: modelSHA256, backendKey: backendKey)
        try? FileManager.default.createDirectory(at: modelsDirectory, withIntermediateDirectories: true)
        let payload = String(
            format: "\(Self.formatVersion) %.2f %.2f %d\n",
            entry.prefillTokPerSec, entry.decodeTokPerSec, entry.maxDraft)
        try? Data(payload.utf8).write(to: file, options: .atomic)
    }

    /// On Windows Vulkan, checks whether the persistent shader cache directory already holds
    /// compiled pipelines. If empty (fresh install or cleared cache), we still run one warm-up
    /// pass so shader compilation happens in the background instead of on the first Fix.
    static func hasPopulatedVulkanShaderCache(env: [String: String] = ProcessInfo.processInfo.environment) -> Bool {
        #if os(Windows)
        if let override = env["IRIS_VULKAN_CACHE_DIR"], !override.isEmpty {
            let low = override.lowercased()
            if ["0", "off", "none", "false"].contains(low) { return false }
            return directoryHasNonEmptyFile(URL(fileURLWithPath: override))
        }
        guard let localAppData = env["LOCALAPPDATA"], !localAppData.isEmpty else { return false }
        let dir = URL(fileURLWithPath: localAppData)
            .appendingPathComponent("Iris")
            .appendingPathComponent("vulkan-cache")
        return directoryHasNonEmptyFile(dir)
        #else
        return true
        #endif
    }

    private static func directoryHasNonEmptyFile(_ dir: URL) -> Bool {
        guard let items = try? FileManager.default.contentsOfDirectory(
            at: dir, includingPropertiesForKeys: [.fileSizeKey, .isRegularFileKey])
        else { return false }
        for item in items {
            if let values = try? item.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey]),
               values.isRegularFile == true, (values.fileSize ?? 0) > 0
            {
                return true
            }
        }
        return false
    }
}

// MARK: - Whether the graphics card is prepared

/// Remembers that a card's driver has built every program a check needs (`CardPreparation`), for
/// this card, model and llama.cpp. On this computer and not beside the model, which can sit on a
/// drive that goes to another one.
struct CardPreparationFile: Sendable {
    let url: URL

    init(folder: URL, modelSHA256: String, backendKey: String) {
        let raw = "\(CardPreparation.version)|\(modelSHA256)|\(backendKey)"
        let key = IrisSHA256.hex(IrisSHA256.hash(Array(raw.utf8))).prefix(16)
        url = folder.appendingPathComponent("card-\(key).txt")
    }

    /// `%LOCALAPPDATA%\Iris` on Windows; elsewhere (tests) the models' own folder.
    static func folder(env: [String: String], modelsDirectory: URL) -> URL {
        guard let local = env["LOCALAPPDATA"], !local.isEmpty else { return modelsDirectory }
        return URL(fileURLWithPath: local).appendingPathComponent("Iris")
    }

    var record: CardPreparation.Record {
        (try? String(contentsOf: url, encoding: .utf8)).flatMap { CardPreparation.Record(text: $0) } ?? .init()
    }

    /// A folder that can't be written to only means preparing again at the next start.
    func remember(_ record: CardPreparation.Record) {
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? Data(record.text.utf8).write(to: url, options: .atomic)
    }

    /// Runs `prepare`, noted as begun while it lasts and as done after it. Not at all when that can't
    /// be noted: one that ends the helper would end it again at every start. Throws when the load was
    /// cancelled, or when it cost the model its session (`isAlive`), which leaves nothing to answer
    /// with. Any other failure only means slower first checks, as before Iris prepared cards.
    func during(
        _ before: CardPreparation.Record, isAlive: () -> Bool, prepare: () async throws -> Void
    ) async throws {
        remember(before.begun)
        guard record == before.begun else {
            stderrLog("llama: can't note that the graphics card is being prepared; going on without")
            return
        }
        do {
            try await prepare()
            remember(before.done)
        } catch is CancellationError {
            // Unless another helper finished it meanwhile.
            if record == before.begun { remember(before) }
            throw CancellationError()
        } catch {
            stderrLog("llama: couldn't prepare the graphics card (\(error))")
            if !isAlive() { throw error }
        }
    }
}

// MARK: - The runtime

/// An add-on on this PC, ready to be loaded with the model it was made for.
struct LlamaAddon: Equatable, Sendable {
    let file: URL
    let bytes: Int64
    let sha256: String
    /// When it's on, and how hard Fix is pushed with it.
    let rule: FixAddon
}

/// What the worker thread owns.
struct LlamaWorkerState {
    var model: OpaquePointer?
    var session: CLLamaTokenSession?
    /// The add-on to load with the model (nil: none, or the last try with it failed).
    var addonFile: URL?
    /// Why that try failed.
    var addonRefusal: Error?
    /// The note about the load in progress.
    var breadcrumb: LoadingBreadcrumb?
    /// Whether the model in memory has it.
    var hasAddon = false
    /// Active session context window (starts at `plan.initialNCtx` = 2048; lazily expands to `plan.nCtx` = 6144).
    var activeNCtx: Int = LlamaContextPlan.initialDynamicContextTokens
    /// Effective KV type of the active session (`q8_0` default, or `f16` if GPU fell back).
    var effectiveKVType: LlamaKVType = .q8_0
    /// Effective `swa_full` flag of the active session.
    var effectiveSwaFull: Bool = false
    /// Effective microbatch size of the active session.
    var effectiveUBatch: Int = 256
    /// Whether the active session offloads KQV to GPU.
    var effectiveOffloadKQV: Bool = false
    /// Prefix plans by cache key (nil inside: that prompt has no fixed part worth saving).
    var plans: [String: LlamaPrefixPlan?] = [:]
    /// Saved prefix states in memory, by `cacheKey#prefixSHA`.
    var ram = SnapshotLRUCache<String>(maxBytes: 0)
    /// Prefix currently resident in the live KV cache (positions `0 ..< activePrefixCount`), for
    /// zero-copy in-place trim on consecutive attention-only requests (`iris_session_trim`).
    var activePrefixKey: String?
    var activePrefixCount = 0
    /// Persistent multi-tone prefix slots (`1 ... capacity`) kept hot in VRAM/RAM alongside seq 0.
    var slotTable = LlamaPrefixSlotTable(capacity: 0)
    /// Most draft tokens to verify at once, set by the warm-up's measured speeds.
    var maxDraft = LlamaContextPlan.defaultMaxDraftCap
    /// GGUF `general.sampling.top_k` read from the model, falling back to `family.defaultTopK`.
    var defaultTopK = LlamaModelFamily.qwen35.defaultTopK
    /// The last answer's counts (what the log line says), for tests.
    var lastStats: LlamaGenerationStats?
}

/// Cancellable idle timer that shrinks an expanded `llama_context` (`4096`/`6144`) back down
/// to `initialDynamicContextTokens` (`2048`) once the worker has been quiet for `delay`.
/// Cancels immediately whenever an urgent request arrives or the runtime shuts down.
final class IdleShrinkController: @unchecked Sendable {
    let delay: Duration
    private let lock = NSLock()
    private var task: Task<Void, Never>?
    private var generation: UInt64 = 0

    init(delay: Duration = LlamaContextPlan.defaultIdleShrinkDelay) {
        self.delay = delay
    }

    var isScheduled: Bool {
        lock.lock()
        defer { lock.unlock() }
        return task != nil
    }

    func cancel() {
        lock.lock()
        generation &+= 1
        let prior = task
        task = nil
        lock.unlock()
        prior?.cancel()
    }

    func schedule(
        isQuiet: @escaping @Sendable () -> Bool,
        perform: @escaping @Sendable () async -> Void
    ) {
        lock.lock()
        generation &+= 1
        let myGen = generation
        let prior = task
        let sleepDelay = delay
        let newTask = Task.detached(priority: .utility) { [weak self] in
            do {
                try await Task.sleep(for: sleepDelay)
            } catch {
                return
            }
            guard let self, self.isCurrent(myGen) else { return }
            if !isQuiet() {
                do {
                    try await Task.sleep(for: sleepDelay)
                } catch {
                    return
                }
                guard self.isCurrent(myGen), isQuiet() else {
                    self.clearIfCurrent(myGen)
                    return
                }
            }
            await perform()
            self.clearIfCurrent(myGen)
        }
        task = newTask
        lock.unlock()
        prior?.cancel()
    }

    private func isCurrent(_ gen: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return generation == gen && !Task.isCancelled
    }

    private func clearIfCurrent(_ gen: UInt64) {
        lock.lock()
        if generation == gen { task = nil }
        lock.unlock()
    }
}

/// One loaded model and its session, on its own worker thread.
final class LlamaRuntime: @unchecked Sendable {
    let model: LlamaModel
    let family: LlamaModelFamily
    let budget: LlamaBudget
    let plan: LlamaContextPlan
    let modelsDirectory: URL
    let idleShrinkDelay: Duration
    /// "<variant>: <features>" (with " | <gpu>" when Vulkan is registered). Set before `start` returns.
    private(set) var backend = ""
    /// Whether this runtime actually loaded layers onto the Vulkan GPU.
    private(set) var usingGPU = false
    /// Hardware class of the active GPU (`.discrete`, `.integrated`, or `.none` on CPU).
    private(set) var gpuKind: LlamaGpuKind = .none
    /// Actual layers offloaded to GPU (0 on CPU).
    private(set) var gpuLayersOffloaded = 0
    /// Number of persistent tone prefix slots configured at startup (`2048` tier; 0 on tight VRAM/RAM).
    private(set) var prefixSlots = 0
    /// Effective KV cache type after any GPU fallback (`q8_0` default, or `f16`).
    private(set) var effectiveKVType: LlamaKVType = .q8_0
    /// Warm-up cache fingerprint for this loaded backend.
    private(set) var warmupBackendKey = ""
    private(set) var store: PrefixSnapshotStore
    private let worker: InferenceWorker<LlamaWorkerState>
    private let handle: SessionHandle
    private let idleShrink: IdleShrinkController
    private let modelSHA256: String
    /// The add-on in memory with the model, and what it goes by. Set before `start` returns, and the
    /// same for as long as this runtime lives: one that is downloaded meanwhile waits for the next.
    private(set) var addon: LlamaAddon?
    private let systemMemoryGB: Int
    private let lightMode: Bool
    private let gpuOverride: LlamaGpuOverride
    private let prefixSlotsOverride: Int?
    private let healthLock = NSLock()
    private var healthy = true
    private var livePrefixSlots = 0

    var currentPrefixSlots: Int {
        healthLock.lock()
        defer { healthLock.unlock() }
        return livePrefixSlots
    }

    private func setLivePrefixSlots(_ count: Int) {
        healthLock.lock()
        livePrefixSlots = max(0, count)
        healthLock.unlock()
    }

    private var isHealthy: Bool {
        healthLock.lock()
        defer { healthLock.unlock() }
        return healthy
    }

    func markUnhealthy() {
        healthLock.lock()
        healthy = false
        healthLock.unlock()
    }

    /// Most prefix plans remembered; more distinct prompts than this start the memo afresh.
    private static let maxPlans = 64
    /// A warm-up a check preempted is queued again (behind it) this many times.
    private static let warmUpAttempts = 3

    /// Nothing loaded yet: `start` does that (tests make one as it is).
    init(
        model: LlamaModel, budget: LlamaBudget, plan: LlamaContextPlan, modelsDirectory: URL,
        systemMemoryGB: Int, lightMode: Bool, gpuOverride: LlamaGpuOverride, prefixSlotsOverride: Int?,
        idleShrinkDelay: Duration
    ) {
        self.model = model
        family = model.family
        self.budget = budget
        self.plan = plan
        self.modelsDirectory = modelsDirectory
        self.idleShrinkDelay = idleShrinkDelay
        self.idleShrink = IdleShrinkController(delay: idleShrinkDelay)
        self.systemMemoryGB = systemMemoryGB
        self.lightMode = lightMode
        self.gpuOverride = gpuOverride
        self.prefixSlotsOverride = prefixSlotsOverride
        modelSHA256 = model.sha256
        effectiveKVType = plan.kvType
        store = PrefixSnapshotStore(
            modelsDirectory: modelsDirectory, model: model.rawValue, modelSHA256: model.sha256,
            kvType: plan.kvType, rollback: plan.rollback, llamaCommit: LlamaPin.commit)
        let handle = SessionHandle()
        self.handle = handle
        var state = LlamaWorkerState()
        state.activeNCtx = plan.initialNCtx
        state.effectiveKVType = plan.kvType
        state.ram = SnapshotLRUCache<String>(maxBytes: plan.snapshotRamBytes)
        state.defaultTopK = model.family.defaultTopK
        worker = InferenceWorker(
            name: "iris.llama.worker", state: state,
            onShutdown: { handle.requestShutdown() },
            teardown: { state in
                state.ram.clear()
                state.plans.removeAll()
                state.activePrefixKey = nil
                state.activePrefixCount = 0
                state.slotTable.clear()
                let session = handle.take()
                state.session = nil
                if let session { iris_session_free(session) }
                if let model = state.model { iris_model_free(model) }
                state.model = nil
            })
    }

    /// Loads `model` from `file` with a session sized by `budget`, then warms it up in the
    /// background (or skips warm-up when cached speeds + shader cache are already present).
    /// Automatically offloads to Vulkan on Windows when VRAM and RAM allow, falling back cleanly
    /// from `Q8_0` to `F16` KV on GPU before falling back to CPU. Cancelling the calling task stops the load.
    static func start(
        model: LlamaModel, budget: LlamaBudget, file: URL? = nil,
        modelsDirectory: URL = LlamaEngine.modelsDirectory,
        memoryGB: Int = LlamaModel.memoryGB,
        availableMemoryBytes: UInt64? = nil,
        lightMode: Bool = false,
        isARM64: Bool = false,
        idleShrinkDelay: Duration = LlamaContextPlan.defaultIdleShrinkDelay,
        preparesCard: Bool = true,
        addon: LlamaAddon? = nil
    ) async throws -> LlamaRuntime {
        let plan = LlamaContextPlan.make(budget: budget, family: model.family)
        let initialNCtx = plan.initialNCtx
        let breadcrumb = LoadingBreadcrumb(modelsDirectory: modelsDirectory)
        let cardMemory = LlamaCardMemory(folder: modelsDirectory, commit: LlamaPin.commit)
        let env = ProcessInfo.processInfo.environment
        // What the last load left, read once and before this one writes over it. One thing gets the blame:
        // the add-on, or else the graphics card (`cardMemory`) and repacking.
        let leftover = breadcrumb.read()?.told(by: env, reader: LoadingBreadcrumb.pid)
        let blamed = cardMemory.addonToBlame(leftover)
        if let blamed {
            // Counted, so it goes: a start that stops before its own mark mustn't count it again.
            if breadcrumb.setAddonStrikes(breadcrumb.addonStrikes(sha256: blamed) + 1, sha256: blamed) { breadcrumb.clear() }
        }
        let blamesAddon = blamed != nil
        let allowed = addon.flatMap { $0.sha256 != blamed && !breadcrumb.hasGivenUp(addon: $0.sha256) ? $0 : nil }
        if blamesAddon { stderrLog("llama: the last load with an add-on didn't finish; leaving it out this time") }
        if let addon, allowed == nil {
            HelperNews.addon(breadcrumb.hasGivenUp(addon: addon.sha256) ? .givenUp : .leftOut, model: model.rawValue)
        }
        let safeModeRepack = !blamesAddon && breadcrumb.crashedWithRepack(model: model.rawValue)
        let dynamicRepack = LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: plan.repack, memoryGB: memoryGB, availableMemoryBytes: availableMemoryBytes,
            modelDownloadBytes: model.downloadBytes, isARM64: isARM64)
        let repack = dynamicRepack && !safeModeRepack
        if safeModeRepack { stderrLog("llama: the last load of \(model.rawValue) didn't finish; loading without repacking") }

        let gpuOverride = LlamaGpuOverride.fromEnvironment(env)
        let prefixSlotsOverride = LlamaGpuOverride.prefixSlotsFromEnvironment(env)
        let runtime = LlamaRuntime(
            model: model, budget: budget, plan: plan, modelsDirectory: modelsDirectory,
            systemMemoryGB: memoryGB, lightMode: lightMode,
            gpuOverride: gpuOverride, prefixSlotsOverride: prefixSlotsOverride,
            idleShrinkDelay: idleShrinkDelay)
        let path = (file ?? model.file).path
        let handle = runtime.handle
        let cpuPrefixSlots = prefixSlotsOverride ?? LlamaContextPlan.cpuPrefixSlots(
            memoryGB: memoryGB, lightMode: lightMode, modelBytes: model.modelBytes, family: model.family)
        let warmupCache = WarmupCache(modelsDirectory: modelsDirectory)

        struct StartOutcome: Sendable {
            let backend: String
            let usingGPU: Bool
            let gpuKind: LlamaGpuKind
            let gpuLayers: Int
            let prefixSlots: Int
            let effectiveRepack: Bool
            let kvType: LlamaKVType
            let activeNCtx: Int
            let effectiveUBatch: Int
            let gpuReason: String
            let warmupKey: String
            let cachedWarmup: WarmupCache.Entry?
            let firstWordSeconds: Double
            let hasAddon: Bool
            /// Whether this load had one to try: not while the card is on trial.
            let triedAddon: Bool
            let addonRefusal: Error?
            let cardIsProving: Bool
        }

        @Sendable func swaFull(for kvType: LlamaKVType, prefixSlots: Int) -> Bool {
            // On Gemma 4 with multi-slot prefix sharing (`n_seq_max > 1`), `swa_full = true` avoids
            // llama.cpp's multi-sequence SWA slowdown while Q8_0 keeps the SWA buffer compact.
            model.family == .gemma4 && prefixSlots > 0 && kvType == .q8_0
        }

        let outcome: StartOutcome
        do {
            // On the worker, not this task's thread: on Windows the backend loads its DLLs,
            // selects the CPU variant, and probes Vulkan. Urgent: nothing may preempt the load.
            outcome = try await runtime.worker.run(priority: .urgent) { state, token in
                // Nothing is written over what the last load left before `beforeLoad` has counted it: starting
                // the engine can fail, and crash, by itself.
                let backend = try LlamaBackend.initialize()
                let gpuDevice = LlamaBackend.gpuDevice()
                let detectedGpuKind = gpuDevice?.kind ?? .none
                // The last load, if it never finished, is counted here unless the add-on got the blame.
                let card = gpuOverride == .off ? nil : gpuDevice.map { LlamaCardMemory.key($0.description) }
                let cardAnswer = cardMemory.beforeLoad(card: card, leftover: blamesAddon ? nil : leftover)
                if let news = cardAnswer.news {
                    stderrLog("llama: \(cardAnswer.note ?? "")")
                    HelperNews.card(news)
                }
                let gpuSafeMode = card != nil && !cardAnswer.useCard
                // A card on trial is tried by itself: a stop then can only be the card's, and an add-on that
                // crashes can't have a good card turned off. The next load has it again.
                var addon = cardAnswer.isTrial ? nil : allowed
                state.breadcrumb = breadcrumb

                // Written down before the model is touched. With an add-on nobody could blame for a crash
                // there's no try.
                func note(repack: Bool, card: String? = nil) {
                    if !breadcrumb.write(model: model.rawValue, repack: repack, card: card, addon: addon?.sha256) { addon = nil }
                    state.addonFile = addon?.file
                }

                func makeGpuPlan(kvType: LlamaKVType) -> LlamaGpuPlan {
                    let basePlan = LlamaGpuPlan.make(
                        device: gpuDevice, modelDownloadBytes: model.downloadBytes + (addon?.bytes ?? 0),
                        layerCount: model.layerCount,
                        kvEstimateBytes: model.kvEstimateBytes(for: kvType, nCtx: initialNCtx, swaFull: false),
                        perLayerEmbdBytes: model.perLayerEmbdBytes,
                        perSlotBytes: model.perSlotBytes(for: kvType),
                        systemMemoryGB: memoryGB, lightMode: lightMode,
                        safeModeDisabled: gpuSafeMode, override: gpuOverride,
                        prefixSlotsOverride: prefixSlotsOverride)
                    if model.family == .gemma4 && basePlan.usesGPU && basePlan.prefixSlots > 0 && kvType == .q8_0 {
                        // Re-evaluate Gemma 4 slots using accurate full-SWA KV bytes so `swa_full`
                        // never overcommits VRAM on 4-6 GB GPUs.
                        return LlamaGpuPlan.make(
                            device: gpuDevice, modelDownloadBytes: model.downloadBytes + (addon?.bytes ?? 0),
                            layerCount: model.layerCount,
                            kvEstimateBytes: model.kvEstimateBytes(for: kvType, nCtx: initialNCtx, swaFull: true),
                            perLayerEmbdBytes: model.perLayerEmbdBytes,
                            perSlotBytes: model.perSlotBytes(for: kvType),
                            systemMemoryGB: memoryGB, lightMode: lightMode,
                            safeModeDisabled: gpuSafeMode, override: gpuOverride,
                            prefixSlotsOverride: prefixSlotsOverride)
                    }
                    return basePlan
                }

                let initialGpuPlan = makeGpuPlan(kvType: plan.kvType)
                var firstWordSeconds = 0.0

                func finishOutcome(
                    usingGPU: Bool, gpuLayers: Int, prefixSlots: Int, effectiveRepack: Bool,
                    kvType: LlamaKVType, gpuReason: String
                ) -> StartOutcome {
                    let key = WarmupCache.backendHash(
                        backend: backend, usingGPU: usingGPU, gpuLayers: gpuLayers,
                        kvType: kvType, repack: effectiveRepack)
                    let cached = warmupCache.load(modelSHA256: model.sha256, backendKey: key)
                    if let cached {
                        state.maxDraft = min(plan.maxDraftCap, max(2, cached.maxDraft))
                    } else {
                        state.maxDraft = LlamaContextPlan.initialMaxDraft(
                            usingGPU: usingGPU, maxDraftCap: plan.maxDraftCap)
                    }
                    return StartOutcome(
                        backend: backend, usingGPU: usingGPU,
                        gpuKind: usingGPU ? detectedGpuKind : .none,
                        gpuLayers: gpuLayers,
                        prefixSlots: prefixSlots, effectiveRepack: effectiveRepack,
                        kvType: kvType, activeNCtx: state.activeNCtx,
                        effectiveUBatch: state.effectiveUBatch,
                        gpuReason: gpuReason, warmupKey: key, cachedWarmup: cached,
                        firstWordSeconds: firstWordSeconds, hasAddon: state.hasAddon,
                        triedAddon: addon != nil || state.addonRefusal != nil,
                        addonRefusal: state.addonRefusal, cardIsProving: cardAnswer.isProving)
                }

                if initialGpuPlan.usesGPU, let card {
                    let gpuRepack = initialGpuPlan.nGpuLayers < 0 ? false : repack
                    note(repack: gpuRepack, card: card)
                    iris_crash_mark_arm(breadcrumb.url.path)
                    defer {
                        iris_crash_mark_disarm()
                        breadcrumb.clear()
                    }

                    // Try primary KV type (`Q8_0`), then fall back to `F16` on GPU before CPU fallback.
                    let kvAttempts: [LlamaKVType] = plan.kvType == .q8_0 ? [.q8_0, .f16] : [plan.kvType]
                    var lastGpuError: Error?
                    for attemptKV in kvAttempts {
                        let attemptPlan = attemptKV == plan.kvType ? initialGpuPlan : makeGpuPlan(kvType: attemptKV)
                        guard attemptPlan.usesGPU else { continue }
                        let attemptRepack = attemptPlan.nGpuLayers < 0 ? false : repack
                        do {
                            var effectiveSlots = attemptPlan.prefixSlots
                            let loadedLayers: Int
                            do {
                                loadedLayers = try Self.load(
                                    path: path, repack: attemptRepack, nGpuLayers: attemptPlan.nGpuLayers,
                                    gpuKind: detectedGpuKind, family: model.family,
                                    offloadKQV: attemptPlan.offloadKQV, hostPerLayerEmbd: attemptPlan.hostPerLayerEmbd,
                                    prefixSlots: effectiveSlots, nCtx: initialNCtx, kvType: attemptKV,
                                    swaFull: swaFull(for: attemptKV, prefixSlots: effectiveSlots),
                                    plan: plan, token: token, into: &state, handle: handle)
                            } catch is CancellationError {
                                throw CancellationError()
                            } catch where effectiveSlots > 0 {
                                // If multi-slot unified KV exceeded actual driver headroom, retry single-sequence
                                // on GPU before falling back to F16 or CPU.
                                Self.teardownWorker(state: &state, handle: handle)
                                stderrLog("llama: Vulkan load with \(effectiveSlots) prefix slots failed (\(error)); retrying single-sequence on GPU")
                                effectiveSlots = 0
                                loadedLayers = try Self.load(
                                    path: path, repack: attemptRepack, nGpuLayers: attemptPlan.nGpuLayers,
                                    gpuKind: detectedGpuKind, family: model.family,
                                    offloadKQV: attemptPlan.offloadKQV, hostPerLayerEmbd: attemptPlan.hostPerLayerEmbd,
                                    prefixSlots: 0, nCtx: initialNCtx, kvType: attemptKV,
                                    swaFull: false, plan: plan, token: token, into: &state, handle: handle)
                            }
                            let asked = ProcessInfo.processInfo.systemUptime
                            try Self.gpuSmokeTest(state: &state, token: token)
                            firstWordSeconds = ProcessInfo.processInfo.systemUptime - asked
                            if loadedLayers > 0 { cardMemory.loadFinished(card: card) }
                            return finishOutcome(
                                usingGPU: loadedLayers > 0, gpuLayers: loadedLayers,
                                prefixSlots: loadedLayers > 0 ? effectiveSlots : 0,
                                effectiveRepack: attemptRepack, kvType: attemptKV,
                                gpuReason: attemptKV == plan.kvType
                                    ? attemptPlan.reason
                                    : "\(attemptPlan.reason), F16 KV fallback")
                        } catch is CancellationError {
                            Self.teardownWorker(state: &state, handle: handle)
                            throw CancellationError()
                        } catch {
                            lastGpuError = error
                            Self.teardownWorker(state: &state, handle: handle)
                            if attemptKV == .q8_0 && kvAttempts.contains(.f16) {
                                stderrLog("llama: Vulkan Q8_0 KV failed (\(error)); retrying with F16 KV on GPU")
                            }
                        }
                    }

                    stderrLog("llama: Vulkan load failed (\(lastGpuError.map(String.init(describing:)) ?? "unknown")); falling back to CPU")
                    iris_crash_mark_disarm()
                    // The card's trial is over, so the add-on may come. Not one that was refused just now.
                    addon = state.addonRefusal == nil ? allowed : nil
                    note(repack: repack)
                    var cpuSlots = cpuPrefixSlots
                    var cpuKV: LlamaKVType = plan.kvType
                    do {
                        _ = try Self.load(
                            path: path, repack: repack, nGpuLayers: 0, gpuKind: .none, family: model.family,
                            offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: cpuSlots,
                            nCtx: initialNCtx, kvType: cpuKV,
                            swaFull: swaFull(for: cpuKV, prefixSlots: cpuSlots),
                            plan: plan, token: token, into: &state, handle: handle)
                    } catch is CancellationError {
                        throw CancellationError()
                    } catch where cpuSlots > 0 {
                        Self.teardownWorker(state: &state, handle: handle)
                        cpuSlots = 0
                        do {
                            _ = try Self.load(
                                path: path, repack: repack, nGpuLayers: 0, gpuKind: .none, family: model.family,
                                offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: 0,
                                nCtx: initialNCtx, kvType: cpuKV, swaFull: false,
                                plan: plan, token: token, into: &state, handle: handle)
                        } catch is CancellationError {
                            throw CancellationError()
                        } catch where cpuKV == .q8_0 {
                            Self.teardownWorker(state: &state, handle: handle)
                            cpuKV = .f16
                            _ = try Self.load(
                                path: path, repack: repack, nGpuLayers: 0, gpuKind: .none, family: model.family,
                                offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: 0,
                                nCtx: initialNCtx, kvType: .f16, swaFull: false,
                                plan: plan, token: token, into: &state, handle: handle)
                        }
                    } catch where cpuKV == .q8_0 {
                        Self.teardownWorker(state: &state, handle: handle)
                        cpuKV = .f16
                        _ = try Self.load(
                            path: path, repack: repack, nGpuLayers: 0, gpuKind: .none, family: model.family,
                            offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: 0,
                            nCtx: initialNCtx, kvType: .f16, swaFull: false,
                            plan: plan, token: token, into: &state, handle: handle)
                    }
                    return finishOutcome(
                        usingGPU: false, gpuLayers: 0, prefixSlots: cpuSlots, effectiveRepack: repack,
                        kvType: cpuKV,
                        gpuReason: cpuKV == .f16
                            ? "CPU fallback after Vulkan error (F16 KV)"
                            : "CPU fallback after Vulkan error")
                } else {
                    addon = allowed  // no card in this load, so none on trial
                    note(repack: repack)
                    defer { breadcrumb.clear() }
                    var effectiveSlots = cpuPrefixSlots
                    var effectiveKV = plan.kvType
                    do {
                        _ = try Self.load(
                            path: path, repack: repack, nGpuLayers: 0, gpuKind: .none, family: model.family,
                            offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: effectiveSlots,
                            nCtx: initialNCtx, kvType: effectiveKV,
                            swaFull: swaFull(for: effectiveKV, prefixSlots: effectiveSlots),
                            plan: plan, token: token, into: &state, handle: handle)
                    } catch is CancellationError {
                        throw CancellationError()
                    } catch where effectiveSlots > 0 {
                        Self.teardownWorker(state: &state, handle: handle)
                        stderrLog("llama: CPU load with \(effectiveSlots) prefix slots failed (\(error)); retrying single-sequence")
                        effectiveSlots = 0
                        do {
                            _ = try Self.load(
                                path: path, repack: repack, nGpuLayers: 0, gpuKind: .none, family: model.family,
                                offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: 0, nCtx: initialNCtx,
                                kvType: effectiveKV, swaFull: false, plan: plan, token: token,
                                into: &state, handle: handle)
                        } catch is CancellationError {
                            throw CancellationError()
                        } catch where effectiveKV == .q8_0 {
                            Self.teardownWorker(state: &state, handle: handle)
                            effectiveKV = .f16
                            _ = try Self.load(
                                path: path, repack: repack, nGpuLayers: 0, gpuKind: .none, family: model.family,
                                offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: 0, nCtx: initialNCtx,
                                kvType: .f16, swaFull: false, plan: plan, token: token,
                                into: &state, handle: handle)
                        }
                    } catch where effectiveKV == .q8_0 {
                        Self.teardownWorker(state: &state, handle: handle)
                        effectiveKV = .f16
                        _ = try Self.load(
                            path: path, repack: repack, nGpuLayers: 0, gpuKind: .none, family: model.family,
                            offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: 0, nCtx: initialNCtx,
                            kvType: .f16, swaFull: false, plan: plan, token: token,
                            into: &state, handle: handle)
                    }
                    return finishOutcome(
                        usingGPU: false, gpuLayers: 0, prefixSlots: effectiveSlots,
                        effectiveRepack: repack, kvType: effectiveKV, gpuReason: initialGpuPlan.reason)
                }
            }
        } catch {
            await runtime.shutdown()
            throw error
        }

        runtime.backend = outcome.backend
        runtime.usingGPU = outcome.usingGPU
        runtime.gpuKind = outcome.gpuKind
        runtime.gpuLayersOffloaded = outcome.gpuLayers
        runtime.prefixSlots = outcome.prefixSlots
        runtime.setLivePrefixSlots(outcome.prefixSlots)
        runtime.effectiveKVType = outcome.kvType
        runtime.warmupBackendKey = outcome.warmupKey
        if outcome.triedAddon {
            if outcome.hasAddon { runtime.addon = allowed }
            HelperNews.addon(outcome.hasAddon ? .inUse : .refused, model: model.rawValue, why: outcome.addonRefusal)
        }
        if outcome.usingGPU || outcome.kvType != plan.kvType {
            runtime.store = PrefixSnapshotStore(
                modelsDirectory: modelsDirectory, model: model.rawValue, modelSHA256: model.sha256,
                kvType: outcome.kvType, rollback: plan.rollback, llamaCommit: LlamaPin.commit,
                gpuOffload: outcome.usingGPU)
        }
        runtime.store.prepare()

        let slotNote = outcome.prefixSlots > 0 ? ", \(outcome.prefixSlots) prefix slots" : ""
        let execSummary = outcome.usingGPU
            ? "gpu \(outcome.gpuLayers) layers\(slotNote) (\(outcome.gpuReason))"
            : "cpu\(slotNote) (\(outcome.gpuReason))"
        stderrLog("llama: \(model.rawValue) ready on \(runtime.backend) [\(execSummary)] "
            + "(n_ctx \(outcome.activeNCtx)/\(plan.nCtx), n_ubatch \(outcome.effectiveUBatch), kv \(outcome.kvType), repack \(outcome.effectiveRepack), "
            + "add-on \(runtime.addon.map { String($0.sha256.prefix(8)) } ?? "none"))")
        if outcome.usingGPU && preparesCard {
            // Still loading as far as anybody else knows, so no check's time runs out over it. It has
            // a mark of its own: closing Iris in the middle isn't a load the card broke, a crash is.
            do {
                try await runtime.prepareCard(
                    firstWordSeconds: outcome.firstWordSeconds, isProving: outcome.cardIsProving, env: env)
            } catch {
                await runtime.shutdown()
                if error is CancellationError { throw error }
                // It cost the model its session (the card is full, or gone). Load once more as before
                // Iris prepared cards: that decides again between the card and the processor.
                stderrLog("llama: loading \(model.rawValue) again without preparing the graphics card")
                return try await start(
                    model: model, budget: budget, file: file, modelsDirectory: modelsDirectory,
                    memoryGB: memoryGB, availableMemoryBytes: availableMemoryBytes, lightMode: lightMode,
                    isARM64: isARM64, idleShrinkDelay: idleShrinkDelay, preparesCard: false, addon: runtime.addon)
            }
        }
        // It finished, and so did preparing the card, whether the add-on was any good or not: nothing crashed.
        // Not before: one that crashes while the card is prepared for it would never be given up.
        if outcome.triedAddon, let allowed { breadcrumb.setAddonStrikes(0, sha256: allowed.sha256) }
        let canSkipWarmup = outcome.cachedWarmup != nil
            && (!outcome.usingGPU || WarmupCache.hasPopulatedVulkanShaderCache(env: env))
        if let cached = outcome.cachedWarmup, canSkipWarmup {
            stderrLog(String(
                format: "llama: warm-up cached (%.0f tok/s prefill, %.1f tok/s decode, drafts up to %d); skipping synthetic pass",
                cached.prefillTokPerSec, cached.decodeTokPerSec, Int32(clamping: min(plan.maxDraftCap, max(2, cached.maxDraft)))))
        } else {
            runtime.warmUp()
        }
        return runtime
    }

    private static func teardownWorker(state: inout LlamaWorkerState, handle: SessionHandle) {
        state.activePrefixKey = nil
        state.activePrefixCount = 0
        state.slotTable.clear()
        let session = handle.take()
        state.session = nil
        if let session { iris_session_free(session) }
        if let model = state.model { iris_model_free(model) }
        state.model = nil
        state.hasAddon = false
    }

    /// Worker thread: one word read with the add-on, then back to without. While the breadcrumb is
    /// still on disk, and before anybody asks: here it costs a load without it, there it would cost
    /// somebody their Fix.
    private static func tryAddon(session: CLLamaTokenSession, token: CancelToken) throws {
        _ = try session.useAddon(true)
        var tok = try CLLamaTokenSession.tokenize(
            model: session.model, "hi", addSpecial: true, parseSpecial: false).first ?? 0
        var sampled: iris_token = 0
        let status = iris_session_prefill(session.session, &tok, 1, token.raw, &sampled)
        if status == IRIS_CANCELLED { throw CancellationError() }
        try LlamaStatus.check(status)
        _ = try session.useAddon(false)
    }

    /// Worker thread: 1-token forward + sampling pass right after a GPU load to validate Vulkan
    /// shader compilation, Flash Attention + Q8_0 KV, queue submission, and backend sampling while
    /// the crash breadcrumb is still on disk.
    private static func gpuSmokeTest(state: inout LlamaWorkerState, token: CancelToken) throws {
        guard let session = state.session else { throw LlamaError.loadFailed("no session for GPU smoke check") }
        let tokens = try CLLamaTokenSession.tokenize(
            model: session.model, "hi", addSpecial: true, parseSpecial: false)
        guard let first = tokens.first else { return }
        var tok = first
        var sampled: iris_token = 0
        let status = iris_session_prefill(session.session, &tok, 1, token.raw, &sampled)
        if status == IRIS_CANCELLED { throw CancellationError() }
        guard status == IRIS_OK else {
            throw LlamaError.loadFailed(LlamaStatus.lastError(or: "Vulkan smoke test failed"))
        }
        let clearStatus = iris_session_clear(session.session)
        guard clearStatus == IRIS_OK else {
            throw LlamaError.loadFailed(LlamaStatus.lastError(or: "couldn't clear session after Vulkan smoke test"))
        }
    }

    /// Worker thread: creates a fresh `iris_session` over an already-loaded `model` and publishes it.
    private static func createSession(
        model: OpaquePointer, nCtx: Int, uBatch: Int, kvType: LlamaKVType, swaFull: Bool,
        prefixSlots: Int, offloadKQV: Bool, plan: LlamaContextPlan,
        into state: inout LlamaWorkerState, handle: SessionHandle
    ) throws {
        let clampedCtx = max(16, nCtx)
        let clampedUBatch = min(clampedCtx, max(plan.nOutputsMax, uBatch))
        let effectiveSlots = max(0, min(prefixSlots, 16))
        var params = iris_session_params(
            n_ctx: UInt32(clamping: clampedCtx), n_ubatch: UInt32(clamping: clampedUBatch),
            n_outputs_max: UInt32(clamping: plan.nOutputsMax), n_threads: 0, n_threads_batch: 0,
            kv_type: kvType.rawValue, n_rs_seq: UInt32(clamping: plan.nRsSeq),
            n_prefix_slots: UInt32(clamping: effectiveSlots),
            offload_kqv: offloadKQV, swa_full: swaFull, keep_logits: false)
        var created: OpaquePointer?
        let sessionStatus = iris_session_new(model, &params, &created)
        guard sessionStatus == IRIS_OK, let session = created else {
            let message = LlamaStatus.lastError(or: "couldn't set up the model's memory")
            if sessionStatus == IRIS_CANCELLED { throw CancellationError() }
            throw LlamaError.loadFailed(message)
        }
        let tokenSession = CLLamaTokenSession(model: model, session: session, nCtx: clampedCtx)
        state.session = tokenSession
        state.activeNCtx = clampedCtx
        state.effectiveKVType = kvType
        state.effectiveSwaFull = swaFull
        state.effectiveUBatch = clampedUBatch
        state.effectiveOffloadKQV = offloadKQV
        state.slotTable = LlamaPrefixSlotTable(capacity: tokenSession.prefixSlotCount)
        handle.publish(session)
    }

    /// Worker thread: the model with its add-on, if there is one, else without. Whatever goes wrong with
    /// it in (a damaged file, no memory left for both), the same load is tried without it before
    /// anything else is given up for it: the model alone is what Iris had before.
    private static func load(
        path: String, repack: Bool, nGpuLayers: Int, gpuKind: LlamaGpuKind, family: LlamaModelFamily,
        offloadKQV: Bool, hostPerLayerEmbd: Bool,
        prefixSlots: Int, nCtx: Int, kvType: LlamaKVType, swaFull: Bool,
        plan: LlamaContextPlan, token: CancelToken,
        into state: inout LlamaWorkerState, handle: SessionHandle
    ) throws -> Int {
        func once(_ state: inout LlamaWorkerState) throws -> Int {
            try loadOnce(
                path: path, repack: repack, nGpuLayers: nGpuLayers, gpuKind: gpuKind, family: family,
                offloadKQV: offloadKQV, hostPerLayerEmbd: hostPerLayerEmbd, prefixSlots: prefixSlots,
                nCtx: nCtx, kvType: kvType, swaFull: swaFull, plan: plan, token: token,
                into: &state, handle: handle)
        }
        guard state.addonFile != nil else { return try once(&state) }
        do {
            return try once(&state)
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            stderrLog("llama: loading with the add-on failed (\(error)); once more without it")
            teardownWorker(state: &state, handle: handle)
            state.addonFile = nil
            state.addonRefusal = error
            state.breadcrumb?.dropAddon()
            return try once(&state)
        }
    }

    /// Worker thread: the model, its session, and the session's publication for shutdown.
    /// Returns the actual number of layers offloaded to GPU (0 on CPU).
    private static func loadOnce(
        path: String, repack: Bool, nGpuLayers: Int, gpuKind: LlamaGpuKind, family: LlamaModelFamily,
        offloadKQV: Bool, hostPerLayerEmbd: Bool,
        prefixSlots: Int, nCtx: Int, kvType: LlamaKVType, swaFull: Bool,
        plan: LlamaContextPlan, token: CancelToken,
        into state: inout LlamaWorkerState, handle: SessionHandle
    ) throws -> Int {
        var loaded: OpaquePointer?
        let status = path.withCString { cPath in
            var params = iris_model_params(
                path: cPath, repack: repack, vocab_only: false,
                n_gpu_layers: Int32(clamping: nGpuLayers), host_per_layer_embd: hostPerLayerEmbd,
                cancel: token.raw)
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

        // Discrete Vulkan GPUs use 512-token microbatches; integrated GPUs use 256/128 to cut
        // uninterruptible Vulkan cancel stalls 2–4x; CPU keeps plan.nUBatch (256/128).
        let effectiveUBatch = LlamaContextPlan.effectiveUBatch(
            baseUBatch: plan.nUBatch, nCtx: nCtx, usingGPU: info.using_gpu,
            gpuKind: gpuKind, family: family)
        do {
            if let file = state.addonFile {
                // Before the session: its working memory is sized with the add-on.
                let status = file.path.withCString { iris_model_load_addon(model, $0) }
                guard status == IRIS_OK else {
                    throw LlamaError.loadFailed(LlamaStatus.lastError(or: "couldn't load the add-on"))
                }
            }
            try Self.createSession(
                model: model, nCtx: nCtx, uBatch: effectiveUBatch, kvType: kvType, swaFull: swaFull,
                prefixSlots: prefixSlots, offloadKQV: offloadKQV, plan: plan, into: &state, handle: handle)
        } catch {
            iris_model_free(model)
            throw error
        }
        state.model = model
        if iris_model_has_addon(model), let session = state.session {
            try tryAddon(session: session, token: token)
            state.hasAddon = true
        }
        if info.default_top_k > 0 { state.defaultTopK = Int(info.default_top_k) }
        return info.using_gpu ? Int(info.n_gpu_layers) : 0
    }

    // MARK: Preparing the graphics card

    /// Has the card's driver build every program a check needs, unless it has them already
    /// (`CardPreparation`). Throws as `CardPreparationFile.during` does.
    private func prepareCard(firstWordSeconds: Double, isProving: Bool, env: [String: String]) async throws {
        // A processor playing a graphics card (scripts/gpu-check.sh) takes many minutes over this.
        if env["IRIS_LLAMA_GPU_SOFTWARE"] == "1" && env["IRIS_LLAMA_PREPARE"] != "1" { return }
        let file = CardPreparationFile(
            folder: CardPreparationFile.folder(env: env, modelsDirectory: modelsDirectory),
            modelSHA256: weightsSHA256(addon: addon != nil), backendKey: warmupBackendKey)
        let noted = isProving ? file.record.onceMore : file.record
        guard CardPreparation.asksDriver(
            noted, wholeModel: gpuLayersOffloaded >= model.layerCount, firstWordSeconds: firstWordSeconds)
        else { return }
        let card = LlamaBackend.gpuDevice()
        let room = CardPreparation.room(freeBytes: card?.vramFreeBytes ?? 0, totalBytes: card?.vramTotalBytes ?? 0)
        guard room > 0 else {
            stderrLog("llama: too little of the graphics card's memory is free to prepare it")
            return
        }
        var driver = [CChar](repeating: 0, count: 32)
        iris_backend_gpu_driver(&driver, driver.count)
        let before = noted.under(String(cString: driver))
        guard CardPreparation.isNeeded(before, firstWordSeconds: firstWordSeconds) else { return }
        let atOnce = CardPreparation.atOnce(
            before, cores: Int(iris_cpu_physical_cores()), threads: ProcessInfo.processInfo.activeProcessorCount,
            room: room)
        let outputs = plan.nOutputsMax
        let quick = gpuKind == .discrete
        let mark = LoadingBreadcrumb(modelsDirectory: modelsDirectory)
        let cardKey = card.map { LlamaCardMemory.key($0.description) }
        try await file.during(before, isAlive: { isAlive }) {
            try await worker.run(priority: .urgent) { [self] state, token in
                guard let session = state.session else { return }
                mark.write(model: model.rawValue, repack: false, card: cardKey, preparing: atOnce)
                iris_crash_mark_arm(mark.url.path)
                defer {
                    iris_crash_mark_disarm()
                    mark.clear()
                }
                let shapes = CardPreparation.shapes(outputsMax: outputs, quick: quick)
                    .map {
                        iris_shape(
                            read: Int32($0.read), guess: Int32($0.guess), held_back: $0.heldBack, goes_on: $0.goesOn)
                    }
                // Room for a guess and nothing more: these sit on the card beside the real session.
                var helper = iris_session_params(
                    n_ctx: UInt32(outputs * 2), n_ubatch: UInt32(outputs), n_outputs_max: UInt32(outputs),
                    n_threads: 0, n_threads_batch: 0, kv_type: state.effectiveKVType.rawValue, n_rs_seq: 0,
                    n_prefix_slots: 0, offload_kqv: state.effectiveOffloadKQV, swa_full: false, keep_logits: false)
                var left: Int32 = 0
                let began = ProcessInfo.processInfo.systemUptime
                var status = iris_session_prepare(
                    session.session, &helper, shapes, Int32(shapes.count), Int32(atOnce), token.raw, &left)
                if status == IRIS_OK, left == 0, state.hasAddon {
                    // The add-on's own sums are of kinds the model has none of. Whatever the card has
                    // built by now it only builds once, so this is much the shorter half.
                    _ = try session.useAddon(true)
                    // What the card builds from here on is the add-on's, and so is a crash.
                    mark.write(model: model.rawValue, repack: false, card: cardKey, preparing: atOnce, addon: addon?.sha256)
                    status = iris_session_prepare(
                        session.session, &helper, shapes, Int32(shapes.count), Int32(atOnce), token.raw, &left)
                }
                let took = ProcessInfo.processInfo.systemUptime - began
                if status == IRIS_CANCELLED { throw CancellationError() }
                let why = LlamaStatus.lastError(or: "status \(status)")
                try replaceSession(state: &state)
                guard status == IRIS_OK, left == 0 else { throw LlamaError.loadFailed(why) }
                stderrLog(String(
                    format: "llama: prepared the graphics card in %.1f s (%d shapes, %d at once)",
                    took, Int32(shapes.count), Int32(atOnce)))
            }
        }
    }

    /// Worker thread: another session just like this one, over the same model. The one that ran every
    /// size of work keeps the room it grew for them (about 110 MB of the card for Tiny), and after an
    /// allocation failed in it (a nearly full card), llama.cpp crashes at its next use.
    private func replaceSession(state: inout LlamaWorkerState) throws {
        guard let model = state.model else { return }
        let slots = state.slotTable.capacity
        let broken = handle.take()
        state.session = nil
        if let broken { iris_session_free(broken) }
        do {
            try Self.createSessionWithSlotFallback(
                model: model, nCtx: state.activeNCtx, uBatch: state.effectiveUBatch, kvType: state.effectiveKVType,
                swaFull: state.effectiveSwaFull, targetSlots: slots, offloadKQV: state.effectiveOffloadKQV,
                family: family, plan: plan, label: "after preparing the card", into: &state, handle: handle)
            setLivePrefixSlots(state.slotTable.capacity)
        } catch {
            markUnhealthy()
            setLivePrefixSlots(0)
            throw error
        }
    }

    // MARK: Warm-up

    /// Pages the weights in, compiles/caches Vulkan shaders, and measures this machine's speeds
    /// (in the background: a check preempts it), then sizes prompt lookup's drafts to them and
    /// persists the measurement so future launches skip warm-up.
    private func warmUp(attempt: Int = 1) {
        let maxDraftCap = plan.maxDraftCap
        let worker = self.worker
        let isGPU = self.usingGPU
        let warmupCache = WarmupCache(modelsDirectory: modelsDirectory)
        let modelSHA = self.modelSHA256
        let backendKey = self.warmupBackendKey
        Task.detached(priority: .utility) { [weak self] in
            do {
                let preempted = try await worker.run(priority: .background) { state, token -> Bool in
                    guard let session = state.session else { return false }
                    let priorKey = state.activePrefixKey
                    let priorCount = state.activePrefixCount
                    state.activePrefixKey = nil
                    state.activePrefixCount = 0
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
                        maxDraft: maxDraftCap, usingGPU: isGPU)
                    if rates.prefill_tok_s.isFinite, rates.prefill_tok_s > 0,
                       rates.decode_tok_s.isFinite, rates.decode_tok_s > 0
                    {
                        warmupCache.save(
                            modelSHA256: modelSHA, backendKey: backendKey,
                            entry: .init(
                                prefillTokPerSec: rates.prefill_tok_s,
                                decodeTokPerSec: rates.decode_tok_s,
                                maxDraft: state.maxDraft))
                    }
                    // If a real check already ran before warm-up and pinned its prefix in a slot,
                    // restore seq 0 from that slot (<0.1 ms) so Tier 1 in-place trim stays warm.
                    if let priorKey, priorCount > 0,
                       let slot = state.slotTable.slot(for: priorKey, nPast: priorCount),
                       session.loadPrefixSlot(slot, nPast: priorCount),
                       session.nPast == priorCount, !session.isDirty
                    {
                        state.activePrefixKey = priorKey
                        state.activePrefixCount = priorCount
                    }
                    stderrLog(String(
                        format: "llama: warm-up %.0f tok/s prefill, %.1f tok/s decode, drafts up to %d",
                        rates.prefill_tok_s, rates.decode_tok_s, Int32(clamping: state.maxDraft)))
                    return false
                }
                if preempted, attempt < Self.warmUpAttempts, let self, self.isAlive {
                    // Back off 2s so rapid tone-switching never collides with a warm-up retry.
                    try? await Task.sleep(nanoseconds: 2_000_000_000)
                    if self.isAlive { self.warmUp(attempt: attempt + 1) }
                }
            } catch {
                // Preempted before it started, or unloaded: back off before retrying.
                if !worker.isClosing, attempt < Self.warmUpAttempts, let self {
                    try? await Task.sleep(nanoseconds: 2_000_000_000)
                    if self.isAlive { self.warmUp(attempt: attempt + 1) }
                }
            }
        }
    }

    // MARK: Prefix states

    /// Under which session size prompts are saved, and whether at once (`LlamaSnapshotFiling`).
    private var filing: LlamaSnapshotFiling {
        LlamaSnapshotFiling(
            family: family, usingGPU: usingGPU, startingNCtx: plan.initialNCtx, startingSlots: prefixSlots)
    }

    /// What read a saved prompt: the model alone, or the model with this very add-on.
    private func weightsSHA256(addon on: Bool) -> String {
        guard on, let addon else { return modelSHA256 }
        return IrisSHA256.hex(IrisSHA256.hash(Array("\(modelSHA256)+\(addon.sha256)".utf8)))
    }

    private func metadata(
        for prefix: LlamaPrefixPlan, cacheKey: String, state: LlamaWorkerState
    ) -> LlamaSnapshotMetadata {
        LlamaSnapshotMetadata(
            abiVersion: IRIS_LLAMA_ABI, llamaCommit: LlamaPin.commit,
            modelSHA256: weightsSHA256(addon: FixAddon.named(in: cacheKey) != nil),
            nCtx: filing.nCtx(active: state.activeNCtx), kvType: UInt32(clamping: state.effectiveKVType.rawValue),
            nRsSeq: UInt32(clamping: plan.nRsSeq), swaFull: state.effectiveSwaFull,
            nSeqMax: filing.nSeqMax(activeSlots: state.slotTable.capacity),
            prefixTokenCount: UInt32(clamping: prefix.prefixTokens.count),
            prefixTokensSHA256: prefix.prefixSHA256)
    }

    @discardableResult
    private static func pinCurrentPrefix(
        key: String, nPast: Int, session: CLLamaTokenSession, slotTable: inout LlamaPrefixSlotTable
    ) -> Int? {
        guard session.prefixSlotCount > 0, let slot = slotTable.allocateSlot(for: key) else { return nil }
        guard session.savePrefixSlot(slot) else { return nil }
        slotTable.record(key: key, slot: slot, nPast: nPast)
        return slot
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

    /// The saved state for this prefix: memory first, then disk. Keeps a RAM copy only when
    /// resident prefix slots are unavailable (otherwise the caller pins directly into a slot).
    private func savedState(
        cacheKey: String, prefix: LlamaPrefixPlan, state: inout LlamaWorkerState
    ) -> Data? {
        let key = Self.ramKey(cacheKey, prefix)
        if let blob = state.ram.get(key) { return blob }
        guard let blob = store.load(
            key: cacheKey, expected: metadata(for: prefix, cacheKey: cacheKey, state: state), anySlotCount: filing.anySession)
        else { return nil }
        if state.slotTable.capacity == 0 {
            state.ram.put(key, blob)
        }
        return blob
    }

    private func keep(
        _ blob: Data, cacheKey: String, prefix: LlamaPrefixPlan, state: inout LlamaWorkerState,
        keepInRam: Bool
    ) {
        if keepInRam {
            state.ram.put(Self.ramKey(cacheKey, prefix), blob)
        }
        store.save(key: cacheKey, metadata: metadata(for: prefix, cacheKey: cacheKey, state: state), blob: blob)
    }

    /// Persists a freshly-pinned prefix slot to disk once the worker has been quiet for 2s,
    /// keeping uncancellable PCIe readback + SHA-256 + disk I/O off both cold TTFT and rapid
    /// tone-switching paths. Where `filing.anySession`, a prompt is saved during its first answer
    /// instead (`savePinned`): a quick step to the next tone would take the slot, or the quiet,
    /// before this gets to run.
    private func scheduleDeferredSlotSnapshot(
        slot: Int, key: String, cacheKey: String, prefix: LlamaPrefixPlan, expectedNCtx: Int
    ) {
        let worker = self.worker
        Task.detached(priority: .utility) { [weak self] in
            // Wait until the worker is quiet (2s after last urgent check) so a fast Tab switch
            // never blocks behind an uncancellable 20–50 MB `snapshotSlot` copy.
            for _ in 0 ..< 2 {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                guard let self, self.isAlive else { return }
                if self.isQuiet() { break }
            }
            guard let self, self.isAlive, self.isQuiet() else { return }
            _ = try? await worker.run(priority: .background) { [self] state, token in
                guard !token.isFired,
                      let session = state.session,
                      state.activeNCtx == expectedNCtx,
                      state.slotTable.slot(for: key, nPast: prefix.prefixTokens.count) == slot
                else { return }
                guard let blob = try? session.snapshotSlot(slot) else { return }
                self.store.save(key: cacheKey, metadata: self.metadata(for: prefix, cacheKey: cacheKey, state: state), blob: blob)
            }
        }
    }

    // MARK: Requests

    /// Reads the fixed part of a prompt ahead of the request that needs it, and keeps its state
    /// in a resident slot (when a free slot exists) and on disk. Gives way to any check. The turns'
    /// last message is the rewriter's stand-in ("x"), and the plan holds none of it whatever it is.
    func prewarm(turns: [PromptTurn], cacheKey: String) async {
        do {
            try await worker.run(priority: .background) { [self] state, token in
                guard !token.isFired, let session = state.session else { return }
                session.cancel = token
                defer { session.cancel = nil }
                guard let prefix = try prefixPlan(turns, cacheKey: cacheKey, session: session, state: &state) else {
                    return
                }
                let key = Self.ramKey(cacheKey, prefix)
                let count = prefix.prefixTokens.count
                // Fast path: already pinned in a resident prefix slot — skip disk I/O & SHA-256 entirely.
                if state.slotTable.slot(for: key, nPast: count) != nil {
                    return
                }
                guard !token.isFired else { return }
                // The name says which weights are to read it. Not loaded (any more): nothing to read ahead.
                let addon = FixAddon.named(in: cacheKey)
                guard addon == nil || (state.hasAddon && addon == self.addon?.rule) else { return }
                if try session.useAddon(addon != nil) {
                    state.activePrefixKey = nil
                    state.activePrefixCount = 0
                }
                if let existing = savedState(cacheKey: cacheKey, prefix: prefix, state: &state) {
                    guard !token.isFired else { return }
                    // Already on disk/RAM: if a free prefix slot is available, hydrate it in the
                    // background so the very first check or tone switch hits the slot with zero copy.
                    if session.prefixSlotCount > 0, state.slotTable.hasFreeSlot {
                        state.activePrefixKey = nil
                        state.activePrefixCount = 0
                        do {
                            try session.restore(snapshot: existing, nPast: count)
                            if session.nPast == count, !session.isDirty {
                                if Self.pinCurrentPrefix(
                                    key: key, nPast: count, session: session, slotTable: &state.slotTable) != nil
                                {
                                    state.ram.remove(key)
                                }
                                state.activePrefixKey = key
                                state.activePrefixCount = count
                            }
                            return
                        } catch is CancellationError {
                            throw CancellationError()
                        } catch LlamaSessionError.cancelled {
                            throw LlamaSessionError.cancelled
                        } catch {
                            state.ram.remove(key)
                            store.remove(key: cacheKey, nCtx: filing.nCtx(active: state.activeNCtx))
                        }
                    } else {
                        return
                    }
                }
                guard !token.isFired else { return }
                state.activePrefixKey = nil
                state.activePrefixCount = 0
                // When a free resident slot exists, prefill + pin directly and defer disk snapshot
                // until idle so prewarm doesn't hold the worker thread for a synchronous readback.
                if !filing.anySession, session.prefixSlotCount > 0, state.slotTable.hasFreeSlot {
                    try LlamaGenerationDriver.prefillPrefixOnly(
                        session: session, turns: turns, family: family, plan: prefix)
                    state.activePrefixKey = key
                    state.activePrefixCount = count
                    if let slot = Self.pinCurrentPrefix(
                        key: key, nPast: count, session: session, slotTable: &state.slotTable)
                    {
                        state.ram.remove(key)
                        scheduleDeferredSlotSnapshot(
                            slot: slot, key: key, cacheKey: cacheKey, prefix: prefix,
                            expectedNCtx: state.activeNCtx)
                        return
                    }
                }
                let blob = try LlamaGenerationDriver.prewarmPrefix(
                    session: session, turns: turns, family: family, plan: prefix)
                state.activePrefixKey = key
                state.activePrefixCount = count
                let pinned = state.slotTable.hasFreeSlot
                    && Self.pinCurrentPrefix(key: key, nPast: count, session: session, slotTable: &state.slotTable) != nil
                if pinned { state.ram.remove(key) }
                keep(blob, cacheKey: cacheKey, prefix: prefix, state: &state, keepInRam: !pinned)
            }
        } catch {
            if !(error is CancellationError), error as? LlamaSessionError != .cancelled {
                stderrLog("llama: prewarm: \(LlamaStatus.publicError(error))")
            }
        }
    }

    /// One answer, streamed. Cancelling (ending the stream) stops the decode within one graph node.
    func stream(
        turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
        modeKind: GenerationModeKind? = nil, logitBiases: [(Int, Float)],
        sectionTokenId: Int?, stopOnFirstTokenId: Int? = nil, chunkDelimiterTokenId: Int? = nil,
        priority: InferenceWorker<LlamaWorkerState>.Priority = .urgent, prefillChunkLimit: Int = 0,
        addon: FixAddon? = nil
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        // A name that says otherwise than the request would file its prompt under the other weights'.
        let cacheKey = FixAddon.named(in: cacheKey) == addon ? cacheKey : nil
        if priority == .urgent {
            idleShrink.cancel()
        }
        return worker.stream(priority: priority) { [self] state, token, yield in
            defer {
                if LlamaContextPlan.shouldShrinkContext(activeNCtx: state.activeNCtx, initialNCtx: plan.initialNCtx),
                   isAlive
                {
                    scheduleIdleShrink()
                }
            }
            do {
                try generate(
                    state: &state, token: token, turns: turns, temperature: temperature, maxTokens: maxTokens,
                    cacheKey: cacheKey, modeKind: modeKind, logitBiases: logitBiases,
                    sectionTokenId: sectionTokenId, stopOnFirstTokenId: stopOnFirstTokenId,
                    chunkDelimiterTokenId: chunkDelimiterTokenId, prefillChunkLimit: prefillChunkLimit,
                    addon: addon, yield: yield)
            } catch {
                throw LlamaStatus.publicError(error)
            }
        }
    }

    /// Schedules a cancellable background shrink-back (`4096`/`6144 -> 2048`) after `idleShrinkDelay`
    /// once the worker is quiet, reclaiming 2–3x KV RAM/VRAM and restoring full `2048` prefix slots.
    private func scheduleIdleShrink() {
        let c = idleShrinkDelay.components
        let delaySeconds = max(0, Double(c.seconds) + Double(c.attoseconds) / 1e18)
        let quietWindow = min(2.0, delaySeconds * 0.5)
        idleShrink.schedule(
            isQuiet: { [weak self] in
                guard let self, self.isAlive else { return false }
                return self.worker.isQuiet(idleFor: quietWindow)
            },
            perform: { [weak self] in
                guard let self, self.isAlive else { return }
                _ = try? await self.worker.run(priority: .background) { [self] state, token in
                    try self.shrinkContextToInitial(state: &state, token: token)
                }
            })
    }

    /// Worker thread: rebuilds an expanded session (`4096`/`6144`) back down to `plan.initialNCtx`
    /// (`2048`) with full `2048` prefix slots. Aborts immediately if an urgent request arrived first.
    private func shrinkContextToInitial(state: inout LlamaWorkerState, token: CancelToken) throws {
        guard !token.isFired,
              let modelPtr = state.model,
              LlamaContextPlan.shouldShrinkContext(activeNCtx: state.activeNCtx, initialNCtx: plan.initialNCtx)
        else { return }
        let oldNCtx = state.activeNCtx
        let targetNCtx = plan.initialNCtx
        let desiredSlots = max(prefixSlots, state.slotTable.capacity)
        let kvType = state.effectiveKVType
        let offloadKQV = state.effectiveOffloadKQV
        let uBatch = LlamaContextPlan.effectiveUBatch(
            baseUBatch: plan.nUBatch, nCtx: targetNCtx, usingGPU: usingGPU,
            gpuKind: gpuKind, family: family)

        // Free expanded session before checking live VRAM/RAM and rebuilding at 2048.
        state.activePrefixKey = nil
        state.activePrefixCount = 0
        state.slotTable.clear()
        state.ram.clear()
        let oldSession = handle.take()
        state.session = nil
        if let oldSession { iris_session_free(oldSession) }

        var targetSlots = desiredSlots
        let wantSwaFull = family == .gemma4 && kvType == .q8_0 && desiredSlots > 0
        if usingGPU, let gpuDevice = LlamaBackend.gpuDevice() {
            targetSlots = LlamaGpuPlan.prefixSlotsForExpandedContext(
                device: gpuDevice,
                expandedKvBytes: model.kvEstimateBytes(for: kvType, nCtx: targetNCtx, swaFull: wantSwaFull),
                perSlotBytes: model.perSlotBytes(for: kvType),
                priorSlots: desiredSlots,
                systemMemoryGB: systemMemoryGB,
                prefixSlotsOverride: prefixSlotsOverride)
        } else if !usingGPU {
            targetSlots = LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
                availableMemoryBytes: LlamaModel.availableMemoryBytes,
                expandedKvBytes: model.kvEstimateBytes(for: kvType, nCtx: targetNCtx, swaFull: wantSwaFull),
                perSlotBytes: model.perSlotBytes(for: kvType),
                priorSlots: desiredSlots,
                memoryGB: systemMemoryGB,
                lightMode: lightMode,
                prefixSlotsOverride: prefixSlotsOverride)
        }
        let targetSwaFull = family == .gemma4 && targetSlots > 0 && kvType == .q8_0

        do {
            try Self.createSessionWithSlotFallback(
                model: modelPtr, nCtx: targetNCtx, uBatch: uBatch, kvType: kvType,
                swaFull: targetSwaFull, targetSlots: targetSlots, offloadKQV: offloadKQV,
                family: family, plan: plan, label: "idle shrink", into: &state, handle: handle)
            setLivePrefixSlots(state.slotTable.capacity)
            stderrLog("llama: idle shrink context \(oldNCtx) -> \(state.activeNCtx) (\(state.slotTable.capacity) prefix slots)")
        } catch {
            markUnhealthy()
            setLivePrefixSlots(0)
            stderrLog("llama: idle shrink context failed (\(error)); will reload cleanly on next check")
            throw error
        }
    }

    /// Worker thread: creates a session with safe prefix-slot fallback (`targetSlots -> 2 -> 0`).
    private static func createSessionWithSlotFallback(
        model: OpaquePointer, nCtx: Int, uBatch: Int, kvType: LlamaKVType,
        swaFull: Bool, targetSlots: Int, offloadKQV: Bool, family: LlamaModelFamily,
        plan: LlamaContextPlan, label: String, into state: inout LlamaWorkerState, handle: SessionHandle
    ) throws {
        do {
            try Self.createSession(
                model: model, nCtx: nCtx, uBatch: uBatch, kvType: kvType,
                swaFull: swaFull, prefixSlots: targetSlots, offloadKQV: offloadKQV,
                plan: plan, into: &state, handle: handle)
        } catch where targetSlots > 2 {
            stderrLog("llama: \(label) with \(targetSlots) slots failed (\(error)); retrying with 2 slots at \(nCtx)")
            do {
                try Self.createSession(
                    model: model, nCtx: nCtx, uBatch: uBatch, kvType: kvType,
                    swaFull: family == .gemma4 && kvType == .q8_0, prefixSlots: 2, offloadKQV: offloadKQV,
                    plan: plan, into: &state, handle: handle)
            } catch {
                stderrLog("llama: \(label) with 2 slots failed (\(error)); retrying single-sequence at \(nCtx)")
                try Self.createSession(
                    model: model, nCtx: nCtx, uBatch: uBatch, kvType: kvType,
                    swaFull: false, prefixSlots: 0, offloadKQV: offloadKQV,
                    plan: plan, into: &state, handle: handle)
            }
        } catch where targetSlots > 0 {
            stderrLog("llama: \(label) with \(targetSlots) slots failed (\(error)); retrying single-sequence at \(nCtx)")
            try Self.createSession(
                model: model, nCtx: nCtx, uBatch: uBatch, kvType: kvType,
                swaFull: false, prefixSlots: 0, offloadKQV: offloadKQV,
                plan: plan, into: &state, handle: handle)
        }
    }

    /// Lazily grows the active session in steps (`2048 -> 4096 -> 6144`) on demand for long
    /// documents without reloading model weights, recomputing VRAM/RAM-safe prefix slots and
    /// Gemma 4 `swaFull` so expanded context never overcommits VRAM on 4–6 GB GPUs or RAM on 4–8 GB PCs.
    private func expandContextForLongDraft(state: inout LlamaWorkerState, targetNCtx: Int) throws {
        let clampedTarget = min(plan.nCtx, max(state.activeNCtx, targetNCtx))
        guard let modelPtr = state.model, clampedTarget > state.activeNCtx else {
            throw RewriteError.tooLong(limit: Rewriter.maxInputCharacters)
        }
        stderrLog("llama: expanding context \(state.activeNCtx) -> \(clampedTarget) for long draft")
        let priorSlots = state.slotTable.capacity
        let kvType = state.effectiveKVType
        let offloadKQV = state.effectiveOffloadKQV
        let uBatch = LlamaContextPlan.effectiveUBatch(
            baseUBatch: plan.nUBatch, nCtx: clampedTarget, usingGPU: usingGPU,
            gpuKind: gpuKind, family: family)

        // Free the old session BEFORE querying live free VRAM / RAM so old KV/slots are released
        // and already-resident model weights are never double-counted.
        state.activePrefixKey = nil
        state.activePrefixCount = 0
        state.slotTable.clear()
        state.ram.clear()
        let oldSession = handle.take()
        state.session = nil
        if let oldSession { iris_session_free(oldSession) }

        // Compute VRAM- or RAM-safe slots and swaFull BEFORE calling `llama_init_from_model`.
        var targetSlots = priorSlots
        let wantSwaFull = family == .gemma4 && kvType == .q8_0 && priorSlots > 0
        if usingGPU, let gpuDevice = LlamaBackend.gpuDevice() {
            targetSlots = LlamaGpuPlan.prefixSlotsForExpandedContext(
                device: gpuDevice,
                expandedKvBytes: model.kvEstimateBytes(for: kvType, nCtx: clampedTarget, swaFull: wantSwaFull),
                perSlotBytes: model.perSlotBytes(for: kvType),
                priorSlots: priorSlots,
                systemMemoryGB: systemMemoryGB,
                prefixSlotsOverride: prefixSlotsOverride)
        } else if !usingGPU {
            targetSlots = LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
                availableMemoryBytes: LlamaModel.availableMemoryBytes,
                expandedKvBytes: model.kvEstimateBytes(for: kvType, nCtx: clampedTarget, swaFull: wantSwaFull),
                perSlotBytes: model.perSlotBytes(for: kvType),
                priorSlots: priorSlots,
                memoryGB: systemMemoryGB,
                lightMode: lightMode,
                prefixSlotsOverride: prefixSlotsOverride)
            if targetSlots < priorSlots {
                stderrLog("llama: CPU RAM pre-check stepped prefix slots \(priorSlots) -> \(targetSlots) for n_ctx \(clampedTarget)")
            }
        }
        let targetSwaFull = family == .gemma4 && targetSlots > 0 && kvType == .q8_0

        do {
            try Self.createSessionWithSlotFallback(
                model: modelPtr, nCtx: clampedTarget, uBatch: uBatch, kvType: kvType,
                swaFull: targetSwaFull, targetSlots: targetSlots, offloadKQV: offloadKQV,
                family: family, plan: plan, label: "expanded context", into: &state, handle: handle)
            setLivePrefixSlots(state.slotTable.capacity)
        } catch {
            markUnhealthy()
            setLivePrefixSlots(0)
            throw error
        }
    }

    private func generate(
        state: inout LlamaWorkerState, token: CancelToken, turns: [PromptTurn], temperature: Float, maxTokens: Int,
        cacheKey: String?, modeKind: GenerationModeKind?, logitBiases: [(Int, Float)], sectionTokenId: Int?,
        stopOnFirstTokenId: Int?, chunkDelimiterTokenId: Int?, prefillChunkLimit: Int, addon: FixAddon?,
        yield: (TextStreamEvent) -> Void
    ) throws {
        var yieldedAny = false
        let wrappedYield: (TextStreamEvent) -> Void = { event in
            yieldedAny = true
            yield(event)
        }
        do {
            try generateOnce(
                state: &state, token: token, turns: turns, temperature: temperature, maxTokens: maxTokens,
                cacheKey: cacheKey, modeKind: modeKind, logitBiases: logitBiases,
                sectionTokenId: sectionTokenId, stopOnFirstTokenId: stopOnFirstTokenId,
                chunkDelimiterTokenId: chunkDelimiterTokenId, prefillChunkLimit: prefillChunkLimit,
                addon: addon, yield: wrappedYield)
        } catch let err where !yieldedAny && state.activeNCtx < plan.nCtx && Self.expansionRequiredTokens(err) != nil {
            let required = Self.expansionRequiredTokens(err) ?? plan.nCtx
            let target = LlamaContextPlan.nextContextTokens(
                current: state.activeNCtx, maxContext: plan.nCtx, required: required) ?? plan.nCtx
            try expandContextForLongDraft(state: &state, targetNCtx: target)
            try generateOnce(
                state: &state, token: token, turns: turns, temperature: temperature, maxTokens: maxTokens,
                cacheKey: cacheKey, modeKind: modeKind, logitBiases: logitBiases,
                sectionTokenId: sectionTokenId, stopOnFirstTokenId: stopOnFirstTokenId,
                chunkDelimiterTokenId: chunkDelimiterTokenId, prefillChunkLimit: prefillChunkLimit,
                addon: addon, yield: yield)
        }
    }

    private static func expansionRequiredTokens(_ error: Error) -> Int? {
        if case LlamaSessionError.contextNeedsExpansion(let required) = error { return required }
        if case RewriteError.tooLong = error { return Int.max }
        if case LlamaSessionError.contextFull = error { return Int.max }
        return nil
    }

    private func generateOnce(
        state: inout LlamaWorkerState, token: CancelToken, turns: [PromptTurn], temperature: Float, maxTokens: Int,
        cacheKey: String?, modeKind: GenerationModeKind?, logitBiases: [(Int, Float)], sectionTokenId: Int?,
        stopOnFirstTokenId: Int?, chunkDelimiterTokenId: Int?, prefillChunkLimit: Int, addon: FixAddon?,
        yield: (TextStreamEvent) -> Void
    ) throws {
        guard let session = state.session else { throw LlamaError.unavailable("no model loaded") }
        // Its push was chosen for that very add-on, and the model was loaded again without it meanwhile, or
        // is another one with its own: a switch in the middle of a check (`LlamaGenerator.checkProtocol`).
        guard addon == nil || (state.hasAddon && addon == self.addon?.rule) else { throw CancellationError() }
        if try session.useAddon(addon != nil) {
            state.activePrefixKey = nil
            state.activePrefixCount = 0
        }
        session.cancel = token
        session.restoreFailed = false
        defer { session.cancel = nil }

        // A plan that can't be made only costs the saved state: the prompt is read whole.
        var prefix: LlamaPrefixPlan?
        var prefixKey: String?
        if let cacheKey {
            prefix = try? prefixPlan(turns, cacheKey: cacheKey, session: session, state: &state)
            if let prefix {
                prefixKey = Self.ramKey(cacheKey, prefix)
            }
        }
        let canReuseInPlace = prefixKey != nil
            && state.activePrefixKey == prefixKey
            && state.activePrefixCount == prefix?.prefixTokens.count
        var slotTable = state.slotTable
        let residentSlot = prefixKey.flatMap { key in
            prefix.flatMap { slotTable.slot(for: key, nPast: $0.prefixTokens.count) }
        }
        // A one-slot CPU would evict its only prefix on every mode switch, often before
        // the idle save runs. Keep that slot hot and use the existing bounded snapshot
        // cache for other prefixes. Only the fixed prompt is captured, never the draft.
        var useSnapshotCache = slotTable.capacity == 0
        if !usingGPU, slotTable.capacity == 1, !slotTable.hasFreeSlot {
            // Leave the same headroom as context expansion. Under pressure, release the
            // extra copies and fall back to rotating the one resident slot.
            let remaining = state.ram.maxBytes - state.ram.totalBytes
            if let available = LlamaModel.availableMemoryBytes,
               available >= LlamaContextPlan.cpuExpandedContextHeadroomBytes + UInt64(remaining) {
                useSnapshotCache = residentSlot == nil
            } else {
                state.ram.clear()
            }
        }
        state.activePrefixKey = nil
        state.activePrefixCount = 0
        var captured: Data?
        var loadedExistingSnapshot = false
        var pinnedFreshSlot: Int?
        let currentStateSnapshot = state
        defer {
            state.slotTable = slotTable
            if let key = prefixKey, pinnedFreshSlot != nil {
                // Slot holds the prefix now: don't keep a duplicate copy in RAM LRU.
                state.ram.remove(key)
            }
            // Taken at the exact end of the fixed prefix, before any of the draft was read: kept
            // even when the answer itself was then cancelled.
            if let captured, let cacheKey, let prefix {
                keep(captured, cacheKey: cacheKey, prefix: prefix, state: &state, keepInRam: pinnedFreshSlot == nil)
            } else if session.restoreFailed, loadedExistingSnapshot, let cacheKey, let prefix {
                // Refused on restore and not replaced (even if cancelled before recapturing):
                // forget the stale snapshot everywhere so the next request refills cleanly.
                state.ram.remove(Self.ramKey(cacheKey, prefix))
                store.remove(key: cacheKey, nCtx: filing.nCtx(active: state.activeNCtx))
            }
        }
        let request = LlamaGenerationRequest(
            turns: turns, family: family, temperature: temperature, maxTokens: maxTokens, cacheKey: cacheKey,
            modeKind: modeKind, logitBiases: logitBiases, sectionTokenId: sectionTokenId,
            stopOnFirstTokenId: stopOnFirstTokenId, chunkDelimiterTokenId: chunkDelimiterTokenId,
            allowAllTonesPLD: true, usingGPU: usingGPU, maxExpandableNCtx: plan.nCtx,
            prefillChunkLimit: prefillChunkLimit, defaultTopK: state.defaultTopK,
            pldEnabled: plan.pldEnabled, maxDraft: state.maxDraft)
        var savePinned: (() -> Void)?
        if filing.anySession, let cacheKey, let prefix {
            let metadata = metadata(for: prefix, cacheKey: cacheKey, state: state)
            savePinned = { [store] in
                guard let slot = pinnedFreshSlot, let blob = try? session.snapshotSlot(slot) else { return }
                store.save(key: cacheKey, metadata: metadata, blob: blob)
            }
        }
        let started = ProcessInfo.processInfo.systemUptime
        var ramCache = state.ram
        let stats: LlamaGenerationStats
        do {
            stats = try LlamaGenerationDriver.generate(
                session: session, request: request, prefixPlan: prefix, existingSnapshot: nil,
                loadSnapshot: { [self] in
                    guard let cacheKey, let prefix, let key = prefixKey else { return nil }
                    if let ramHit = ramCache.get(key) {
                        loadedExistingSnapshot = true
                        return ramHit
                    }
                    guard let diskHit = store.load(
                        key: cacheKey, expected: metadata(for: prefix, cacheKey: cacheKey, state: currentStateSnapshot),
                        anySlotCount: filing.anySession)
                    else { return nil }
                    loadedExistingSnapshot = true
                    if useSnapshotCache {
                        ramCache.put(key, diskHit)
                    }
                    return diskHit
                },
                reuseInPlacePrefix: canReuseInPlace,
                residentPrefixSlot: residentSlot,
                pinPrefix: prefixKey.flatMap { key in
                    prefix.map { p in
                        {
                            guard !useSnapshotCache else { return false }
                            if let slot = Self.pinCurrentPrefix(
                                key: key, nPast: p.prefixTokens.count, session: session, slotTable: &slotTable)
                            {
                                pinnedFreshSlot = slot
                                return true
                            }
                            return false
                        }
                    }
                },
                savePinned: savePinned,
                onCapturedSnapshot: prefix == nil ? nil : { captured = $0 }, onEvent: yield)
        } catch let err as LlamaSessionError where usingGPU {
            state.ram = ramCache
            if case .decodeFailed = err {
                // e.g. Vulkan VK_ERROR_DEVICE_LOST after display sleep/wake or TDR: force clean reload.
                markUnhealthy()
                stderrLog("llama: GPU decode failed (\(err)); will reload cleanly on next check")
            }
            throw err
        } catch {
            state.ram = ramCache
            throw error
        }
        state.ram = ramCache
        if let residentSlot, !stats.prefixTrimmed, !stats.prefixSlotHit, pinnedFreshSlot == nil {
            slotTable.invalidate(slot: residentSlot)
        }
        if let prefixKey, stats.prefixTokens > 0, !session.isDirty, session.nPast >= stats.prefixTokens {
            state.activePrefixKey = prefixKey
            state.activePrefixCount = stats.prefixTokens
        }
        // Deferred post-generation disk persistence for freshly prefilled & slot-pinned prefixes:
        // zero synchronous PCIe readback / SHA-256 / disk write on the cold TTFT path.
        // Not where `savePinned` has already seen to it.
        if savePinned == nil, let slot = pinnedFreshSlot, !stats.snapshotHit, !stats.snapshotCaptured,
           let key = prefixKey, let cacheKey, let prefix
        {
            scheduleDeferredSlotSnapshot(
                slot: slot, key: key, cacheKey: cacheKey, prefix: prefix, expectedNCtx: state.activeNCtx)
        }
        state.lastStats = stats
        let ms = Int((ProcessInfo.processInfo.systemUptime - started) * 1000)
        // Counts only: never a word of the prompt or the answer.
        let prefixMode = stats.prefixTrimmed ? "trimmed"
            : stats.prefixSlotHit ? "slot"
            : stats.snapshotHit ? "restored"
            : stats.snapshotCaptured ? "saved"
            : pinnedFreshSlot != nil ? "pinned" : "read"
        stderrLog("llama: \(ms) ms, prompt \(stats.promptTokens) (prefix \(stats.prefixTokens), \(prefixMode)), "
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

    /// Loaded, healthy, and not shutting down.
    var isAlive: Bool { !isClosing && isHealthy }

    /// `shutdown()` has begun: the model's memory is on its way back.
    var isClosing: Bool { worker.isClosing }

    /// Aborts any decode in flight, frees the session and the model on the worker thread, and
    /// waits for pending disk writes: after it returns, the model file and the prefix folder
    /// can be deleted.
    func shutdown() async {
        idleShrink.cancel()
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
        var gpu: String?
        let result: LlamaSelftest
        do {
            (backend, gpu) = try await worker.run { _, _ in
                let desc = try LlamaBackend.initialize(forceVariant: forceVariant)
                return (desc, LlamaBackend.gpuDevice()?.summary)
            }
            if let modelPath {
                try await worker.run { _, token in try Self.tokenizerSmokeTest(path: modelPath, token: token) }
            }
            result = LlamaSelftest(ok: true, abi: abi, hasLlama: hasLlama, backend: backend, gpu: gpu, error: nil)
        } catch {
            let message: String = switch error {
            case LlamaError.unavailable(let m), LlamaError.loadFailed(let m): m
            case LlamaSessionError.invalidArgument(let m): m
            default: String(describing: error)
            }
            result = LlamaSelftest(ok: false, abi: abi, hasLlama: hasLlama, backend: backend, gpu: gpu, error: message)
        }
        await worker.shutdown()
        return result
    }

    /// Worker thread: loads only the tokenizer of the file at `path` and tokenizes a sentence.
    private static func tokenizerSmokeTest(path: String, token: CancelToken) throws {
        var loaded: OpaquePointer?
        let status = path.withCString { cPath in
            var params = iris_model_params(
                path: cPath, repack: false, vocab_only: true, n_gpu_layers: 0,
                host_per_layer_embd: false, cancel: token.raw)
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
    /// "<variant>: <features>" of the CPU backend (with " | <gpu>" when Vulkan is active), or "".
    public let backend: String
    /// Hardware Vulkan GPU summary, or nil when running CPU-only.
    public let gpu: String?
    /// What went wrong, in the shim's words (never a path or prompt text), or nil.
    public let error: String?

    public init(ok: Bool, abi: Int, hasLlama: Bool, backend: String, gpu: String? = nil, error: String?) {
        self.ok = ok
        self.abi = abi
        self.hasLlama = hasLlama
        self.backend = backend
        self.gpu = gpu
        self.error = error
    }
}

/// One line on the brain's log (stderr).
func stderrLog(_ line: String) {
    LlamaBackend.writeStderr(Data((line + "\n").utf8))
}
