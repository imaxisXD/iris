import CIrisLlama
import Foundation
import Testing
@testable import IrisCore
@testable import IrisLlama

// MARK: - Helpers

/// A thread-safe list of what happened, in order.
private final class EventLog: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [String] = []

    func append(_ item: String) {
        lock.lock()
        items.append(item)
        lock.unlock()
    }

    var all: [String] {
        lock.lock()
        defer { lock.unlock() }
        return items
    }
}

/// A one-shot signal between threads.
/// - Call `waitBlocking()` only on a dedicated OS thread (such as `InferenceWorker`'s thread).
/// - Call `await waitAsync()` from Swift `async` contexts so cooperative pool threads are never
///   blocked (blocking them with a semaphore deadlocks on 2-core Windows CI runners).
private final class Gate: @unchecked Sendable {
    private let lock = NSLock()
    private var opened = false
    private let semaphore = DispatchSemaphore(value: 0)

    var isOpen: Bool {
        lock.lock()
        defer { lock.unlock() }
        return opened
    }

    func open() {
        lock.lock()
        let first = !opened
        opened = true
        lock.unlock()
        if first { semaphore.signal() }
    }

    /// Blocks the calling OS thread until opened or `seconds` pass. Never call from an `async` task.
    func waitBlocking(_ seconds: Double = 5) -> Bool {
        if isOpen { return true }
        return semaphore.wait(timeout: .now() + seconds) == .success || isOpen
    }

    /// Suspends the calling Swift task without blocking its cooperative thread.
    func waitAsync(_ seconds: Double = 5) async -> Bool {
        await eventually(seconds) { self.isOpen }
    }
}

/// Watches how many jobs run at once and on which threads.
private final class Probe: @unchecked Sendable {
    private let lock = NSLock()
    private var inside = 0
    private var maxSeen = 0
    private var threads = Set<ObjectIdentifier>()

    var maxInside: Int {
        lock.lock()
        defer { lock.unlock() }
        return maxSeen
    }

    func enter() {
        lock.lock()
        inside += 1
        maxSeen = max(maxSeen, inside)
        threads.insert(ObjectIdentifier(Thread.current))
        lock.unlock()
    }

    func leave() {
        lock.lock()
        inside -= 1
        lock.unlock()
    }

    var threadCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return threads.count
    }
}

/// Spins (as a decode polls) until `token` fires or `seconds` pass. True when it fired.
private func spin(until token: CancelToken, seconds: Double = 5) -> Bool {
    let deadline = Date().addingTimeInterval(seconds)
    while Date() < deadline {
        if token.isFired { return true }
        Thread.sleep(forTimeInterval: 0.0005)
    }
    return token.isFired
}

/// Polls `condition` for up to `seconds`.
private func eventually(_ seconds: Double = 5, _ condition: () -> Bool) async -> Bool {
    let deadline = Date().addingTimeInterval(seconds)
    while Date() < deadline {
        if condition() { return true }
        try? await Task.sleep(nanoseconds: 1_000_000)
    }
    return condition()
}

private func temporaryDirectory() -> URL {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("iris-llama-tests-\(UUID().uuidString)")
    try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return url
}

private func isCancellation(_ error: Error) -> Bool { error is CancellationError }

// MARK: - The worker

@Suite struct InferenceWorkerTests {
    @Test func jobsRunOneAtATimeOnOneDedicatedThread() async throws {
        let worker = InferenceWorker<Int>(name: "test.serial", state: 0)
        let probe = Probe()
        try await withThrowingTaskGroup(of: Void.self) { group in
            for _ in 0 ..< 64 {
                group.addTask {
                    try await worker.run { state, _ in
                        probe.enter()
                        #expect(!Thread.isMainThread)
                        state += 1
                        Thread.sleep(forTimeInterval: 0.0001)
                        probe.leave()
                    }
                }
            }
            try await group.waitForAll()
        }
        #expect(try await worker.run { state, _ in state } == 64)
        #expect(probe.maxInside == 1)
        #expect(probe.threadCount == 1)
        // The worker's own thread, not a Swift concurrency one.
        #if canImport(Darwin)
        let name = try await worker.run { _, _ in Thread.current.name }
        #expect(name == "test.serial")
        #endif
        await worker.shutdown()
    }

    @Test func urgentJumpsQueuedBackgroundAndPreemptsTheRunningOne() async throws {
        let worker = InferenceWorker<[String]>(name: "test.priority", state: [])
        let started = Gate()
        let running = Task {
            try await worker.run(priority: .background) { state, token in
                state.append("A")
                started.open()
                let fired = spin(until: token)
                state.append(fired ? "A preempted" : "A timed out")
                if fired { throw CancellationError() }
            }
        }
        #expect(await started.waitAsync())
        let b = Task { try await worker.run(priority: .background) { state, _ in state.append("B") } }
        #expect(await eventually { worker.queuedJobs == 1 })
        let c = Task { try await worker.run(priority: .background) { state, _ in state.append("C") } }
        #expect(await eventually { worker.queuedJobs == 2 })
        let urgent = Task { try await worker.run(priority: .urgent) { state, _ in state.append("U") } }

        try await urgent.value
        try await b.value
        try await c.value
        await #expect(throws: CancellationError.self) { try await running.value }
        #expect(try await worker.run { state, _ in state } == ["A", "A preempted", "U", "B", "C"])
        await worker.shutdown()
    }

    @Test func anUrgentJobIsNeverPreemptedByAnother() async throws {
        let worker = InferenceWorker<[String]>(name: "test.urgent", state: [])
        let started = Gate()
        let first = Task {
            try await worker.run(priority: .urgent) { state, token in
                started.open()
                Thread.sleep(forTimeInterval: 0.05)
                state.append(token.isFired ? "first fired" : "first whole")
            }
        }
        #expect(await started.waitAsync())
        try await worker.run(priority: .urgent) { state, _ in state.append("second") }
        try await first.value
        #expect(try await worker.run { state, _ in state } == ["first whole", "second"])
        await worker.shutdown()
    }

    @Test func cancellingAQueuedJobDropsItWithoutRunningIt() async throws {
        let worker = InferenceWorker<[String]>(name: "test.queued", state: [])
        let blocking = Gate()
        let release = Gate()
        let blocker = Task {
            try await worker.run { state, _ in
                blocking.open()
                _ = release.waitBlocking()
                state.append("blocker")
            }
        }
        #expect(await blocking.waitAsync())
        let queued = Task { try await worker.run { state, _ in state.append("queued ran") } }
        #expect(await eventually { worker.queuedJobs == 1 })
        let cancelledAt = Date()
        queued.cancel()
        await #expect(throws: CancellationError.self) { try await queued.value }
        // Dropped at once, while the blocker still holds the thread.
        #expect(Date().timeIntervalSince(cancelledAt) < 1)
        #expect(worker.queuedJobs == 0)
        release.open()
        try await blocker.value
        #expect(try await worker.run { state, _ in state } == ["blocker"])
        await worker.shutdown()
    }

    @Test func aJobCancelledBeforeItIsSubmittedNeverRuns() async throws {
        let worker = InferenceWorker<Int>(name: "test.precancel", state: 0)
        let task = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            return try await worker.run { state, _ in state += 1 }
        }
        await #expect(throws: CancellationError.self) { try await task.value }
        #expect(try await worker.run { state, _ in state } == 0)
        await worker.shutdown()
    }

    @Test func cancellingARunningJobFiresItsToken() async throws {
        let worker = InferenceWorker<Void>(name: "test.running", state: ())
        let started = Gate()
        let job = Task {
            try await worker.run { _, token in
                started.open()
                if spin(until: token) { throw CancellationError() }
            }
        }
        #expect(await started.waitAsync())
        let cancelledAt = Date()
        job.cancel()
        await #expect(throws: CancellationError.self) { try await job.value }
        #expect(Date().timeIntervalSince(cancelledAt) < 1)
        // The thread is free again.
        #expect(try await worker.run { _, _ in 42 } == 42)
        await worker.shutdown()
    }

    @Test func shutdownAbortsTheRunningJobThenTearsDownOnTheWorkerThread() async throws {
        let events = EventLog()
        let probe = Probe()
        let worker = InferenceWorker<Int>(
            name: "test.shutdown", state: 7,
            onShutdown: { events.append("hook") },
            teardown: { state in
                probe.enter()
                events.append("teardown \(state)")
                probe.leave()
                state = -1
            })
        let started = Gate()
        let running = Task {
            try await worker.run { state, token in
                probe.enter()
                events.append("job started")
                started.open()
                let fired = spin(until: token)
                // Still using the state for a moment after the token fired (a graph node finishing):
                // teardown must not have run yet.
                Thread.sleep(forTimeInterval: 0.02)
                state += 0
                events.append(fired ? "job exited" : "job timed out")
                probe.leave()
                if fired { throw CancellationError() }
            }
        }
        #expect(await started.waitAsync())
        let queued = Task { try await worker.run(priority: .background) { _, _ in events.append("queued ran") } }
        #expect(await eventually { worker.queuedJobs == 1 })

        await worker.shutdown()
        await #expect(throws: CancellationError.self) { try await running.value }
        await #expect(throws: CancellationError.self) { try await queued.value }
        #expect(events.all == ["job started", "hook", "job exited", "teardown 7"])
        #expect(probe.threadCount == 1)
        #expect(probe.maxInside == 1)
        #expect(worker.isClosing)

        // Nothing runs after shutdown, and a second shutdown returns at once.
        await #expect(throws: CancellationError.self) { try await worker.run { _, _ in 1 } }
        var streamError: Error?
        let late: AsyncThrowingStream<Int, Error> = worker.stream { _, _, _ in }
        do { for try await _ in late {} } catch { streamError = error }
        #expect(streamError is CancellationError)
        await worker.shutdown()
        #expect(events.all.count == 4)
    }

    @Test func concurrentShutdownsAllWaitForTheSameTeardown() async {
        let events = EventLog()
        let worker = InferenceWorker<Void>(
            name: "test.shutdowns", state: (), onShutdown: { events.append("hook") },
            teardown: { _ in
                Thread.sleep(forTimeInterval: 0.02)
                events.append("teardown")
            })
        await withTaskGroup(of: Void.self) { group in
            for _ in 0 ..< 8 {
                group.addTask {
                    await worker.shutdown()
                    // Every caller returns only after teardown.
                    #expect(events.all.contains("teardown"))
                }
            }
        }
        #expect(events.all == ["hook", "teardown"])
    }

    @Test func streamYieldsInOrderAndEndingItEarlyFiresTheToken() async throws {
        let worker = InferenceWorker<Void>(name: "test.stream", state: ())
        var got: [Int] = []
        let counting: AsyncThrowingStream<Int, Error> = worker.stream { _, _, yield in
            for i in 0 ..< 5 { yield(i) }
        }
        for try await n in counting { got.append(n) }
        #expect(got == [0, 1, 2, 3, 4])

        // The consumer's task is cancelled (how `LlamaGenerator` ends the runtime's stream).
        let firedByCancel = Gate()
        let gotFirst = Gate()
        let consumer = Task {
            let endless: AsyncThrowingStream<Int, Error> = worker.stream { _, token, yield in
                yield(1)
                if spin(until: token) { firedByCancel.open() }
            }
            for try await _ in endless { gotFirst.open() }
        }
        #expect(await gotFirst.waitAsync())
        consumer.cancel()
        #expect(await firedByCancel.waitAsync())
        _ = try? await consumer.value


        let failing: AsyncThrowingStream<Int, Error> = worker.stream { _, _, yield in
            yield(1)
            throw LlamaSessionError.contextFull
        }
        var values: [Int] = []
        var thrown: Error?
        do { for try await n in failing { values.append(n) } } catch { thrown = error }
        #expect(values == [1])
        #expect(thrown as? LlamaSessionError == .contextFull)
        await worker.shutdown()
    }

    @Test func isQuietFollowsUrgentWorkOnly() async throws {
        let worker = InferenceWorker<Void>(name: "test.quiet", state: ())
        #expect(worker.isQuiet(idleFor: 0))
        let started = Gate()
        let release = Gate()
        let job = Task {
            try await worker.run(priority: .urgent) { _, _ in
                started.open()
                _ = release.waitBlocking()
            }
        }
        #expect(await started.waitAsync())
        #expect(!worker.isQuiet(idleFor: 0))
        release.open()
        try await job.value
        #expect(worker.isQuiet(idleFor: 0))
        #expect(!worker.isQuiet(idleFor: 60))
        // Background work never makes it busy.
        let bgStarted = Gate()
        let bgRelease = Gate()
        let bg = Task {
            try await worker.run(priority: .background) { _, _ in
                bgStarted.open()
                _ = bgRelease.waitBlocking()
            }
        }
        #expect(await bgStarted.waitAsync())
        #expect(worker.isQuiet(idleFor: 0))
        bgRelease.open()
        try await bg.value
        await worker.shutdown()
    }

    @Test func manyWorkersUnderLoadShutDownCleanly() async {
        await withTaskGroup(of: Void.self) { group in
            for w in 0 ..< 16 {
                group.addTask {
                    let freed = EventLog()
                    let worker = InferenceWorker<[Int]>(
                        name: "test.stress.\(w)", state: [], teardown: { state in
                            freed.append("freed \(state.count)")
                            state.removeAll()
                        })
                    await withTaskGroup(of: Void.self) { jobs in
                        for i in 0 ..< 40 {
                            jobs.addTask {
                                let priority: InferenceWorker<[Int]>.Priority = i % 2 == 0 ? .urgent : .background
                                _ = try? await worker.run(priority: priority) { state, token in
                                    if token.isFired { throw CancellationError() }
                                    state.append(i)
                                }
                            }
                            if i == 20 { jobs.addTask { await worker.shutdown() } }
                        }
                    }
                    await worker.shutdown()
                    #expect(freed.all.count == 1)
                }
            }
        }
    }
}

// MARK: - Cancel tokens

@Suite struct CancelTokenTests {
    @Test func aFreshTokenIsNotFiredAndFiringIsIdempotent() {
        let token = CancelToken()
        #expect(!token.isFired)
        token.fire()
        token.fire()
        #expect(token.isFired)
    }

    @Test func oneHundredThreadsFireAndReadAcrossEachOther() {
        let count = 100
        let tokens = (0 ..< count).map { _ in CancelToken() }
        let shared = CancelToken()
        let ready = DispatchGroup()
        let done = DispatchGroup()
        let start = DispatchSemaphore(value: 0)
        for i in 0 ..< count {
            ready.enter()
            done.enter()
            let thread = Thread {
                ready.leave()
                start.wait()
                for _ in 0 ..< 200 { _ = shared.isFired; _ = tokens[(i + 50) % count].isFired }
                tokens[i].fire()
                if i % 2 == 0 { shared.fire() }
                tokens[(i + 1) % count].fire()
                done.leave()
            }
            thread.start()
        }
        ready.wait()
        for _ in 0 ..< count { start.signal() }
        #expect(done.wait(timeout: .now() + 10) == .success)
        let allFired = tokens.allSatisfy { $0.isFired }
        #expect(allFired)
        #expect(shared.isFired)
    }
}

// MARK: - Models and errors

@Suite struct LlamaModelAndErrorTests {
    @Test func hardwareAwareRecommendationSelectsTinyOnWeakPCs() {
        #expect(LlamaModel.recommended(memoryGB: 4, logicalCores: 8, hasAVX2: true) == .tiny)
        #expect(LlamaModel.recommended(memoryGB: 8, logicalCores: 8, hasAVX2: false) == .tiny)
        #expect(LlamaModel.recommended(memoryGB: 16, logicalCores: 4, hasAVX2: false) == .tiny)
        #expect(LlamaModel.recommended(memoryGB: 8, logicalCores: 2, hasAVX2: true) == .tiny)
        // 2 physical cores / 4 logical threads (e.g. Core i3-1005G1 / Athlon 3050U on 8 GB) -> Tiny!
        #expect(LlamaModel.recommended(memoryGB: 8, logicalCores: 4, physicalCores: 2, hasAVX2: true) == .tiny)
        #expect(LlamaModel.recommended(memoryGB: 8, logicalCores: 4, physicalCores: 4, hasAVX2: true) == .fast)
        #expect(LlamaModel.recommended(memoryGB: 8, logicalCores: 4, hasAVX2: true) == .fast)
        #expect(LlamaModel.recommended(memoryGB: 16, logicalCores: 2, physicalCores: 2, hasAVX2: true) == .fast)
        #expect(LlamaModel.recommended(memoryGB: 16, logicalCores: 8, hasAVX2: true) == .fast)
        #expect(LlamaModel.hostPhysicalCores >= 1)
        #expect(iris_cpu_physical_cores() >= 1)
    }

    @Test func idleEngineReportsCpuBackendCapabilitiesAndDisablesFastPrefetch() async {
        let engine = LlamaEngine()
        #expect(await engine.backendKind == "cpu")
        #expect(await engine.supportsFastPrefetch == false)

        await engine.setLightMode(true)
        let lightCaps = await engine.capabilities
        #expect(lightCaps.backendId == "cpu")
        #expect(!lightCaps.supportsFastPrefetch)
        #expect(lightCaps.recommendedPartialIntervalMs == 45)
        #expect(lightCaps.recommendedPrewarmSlots == 1)
        #expect(lightCaps.timeLimitScale == 2.0)
        #expect(lightCaps.supportsSelftest)

        await engine.setLightMode(false)
        let normalCaps = await engine.capabilities
        #expect(normalCaps.backendId == "cpu")
        #expect(!normalCaps.supportsFastPrefetch)
        #expect(normalCaps.recommendedPartialIntervalMs == 45)
        #expect(normalCaps.recommendedPrewarmSlots == 2)
        #expect(normalCaps.timeLimitScale == 2.0)
        #expect(normalCaps.supportsSelftest)
    }

    @Test func idleShrinkControllerShrinksExpandedContextWhenQuietAndCancelsOnUrgent() async throws {
        struct MockCtxState {
            var nCtx: Int = 4096
            var slots: Int = 2
            var shrinkRuns: Int = 0
        }
        let worker = InferenceWorker<MockCtxState>(name: "test.idle-shrink", state: MockCtxState())
        let controller = IdleShrinkController(delay: .milliseconds(40))

        // 1. Expanding to 4096 and going quiet shrinks back to 2048 with full 6 prefix slots.
        controller.schedule(
            isQuiet: { worker.isQuiet(idleFor: 0.01) },
            perform: {
                _ = try? await worker.run(priority: .background) { state, token in
                    guard !token.isFired,
                          LlamaContextPlan.shouldShrinkContext(activeNCtx: state.nCtx)
                    else { return }
                    state.nCtx = LlamaContextPlan.initialDynamicContextTokens
                    state.slots = 6
                    state.shrinkRuns += 1
                }
            })
        #expect(await eventually(2.0) { !controller.isScheduled })
        let afterShrink = try await worker.run { state, _ in state }
        #expect(afterShrink.nCtx == 2048)
        #expect(afterShrink.slots == 6)
        #expect(afterShrink.shrinkRuns == 1)

        // 2. Cancelling immediately when an urgent request arrives prevents the shrink from running!
        try await worker.run { state, _ in
            state.nCtx = 6144
            state.slots = 0
        }
        let slowController = IdleShrinkController(delay: .milliseconds(120))
        slowController.schedule(
            isQuiet: { worker.isQuiet(idleFor: 0.01) },
            perform: {
                _ = try? await worker.run(priority: .background) { state, _ in
                    state.nCtx = LlamaContextPlan.initialDynamicContextTokens
                    state.shrinkRuns += 1
                }
            })
        #expect(slowController.isScheduled)
        // Urgent request arrives before the idle delay elapses and cancels shrink.
        slowController.cancel()
        #expect(!slowController.isScheduled)
        try await Task.sleep(for: .milliseconds(180))
        let afterCancel = try await worker.run { state, _ in state }
        #expect(afterCancel.nCtx == 6144)
        #expect(afterCancel.shrinkRuns == 1)

        // 3. When an urgent job is actively running (`!isQuiet`), shrink waits and skips rather than interrupting it.
        let started = Gate()
        let release = Gate()
        let urgentTask = Task {
            try await worker.run(priority: .urgent) { _, _ in
                started.open()
                _ = release.waitBlocking()
            }
        }
        #expect(await started.waitAsync())
        controller.schedule(
            isQuiet: { worker.isQuiet(idleFor: 0.01) },
            perform: {
                _ = try? await worker.run(priority: .background) { state, _ in
                    state.nCtx = LlamaContextPlan.initialDynamicContextTokens
                    state.shrinkRuns += 1
                }
            })
        // Wait past both idle checks while urgent job still holds the worker.
        try await Task.sleep(for: .milliseconds(120))
        release.open()
        try await urgentTask.value
        let afterBusy = try await worker.run { state, _ in state }
        #expect(afterBusy.nCtx == 6144)
        #expect(afterBusy.shrinkRuns == 1)

        await worker.shutdown()
    }
    @Test func familyFollowsTheModelFile() {
        #expect(LlamaModel.fast.family == .qwen35)
        #expect(LlamaModel.tiny.family == .qwen35)
        #expect(LlamaModel.best.family == .gemma4)
        #expect(LlamaModel.lighter.family == .gemma4)
        for model in LlamaModel.allCases {
            // The file name says which family it is.
            let isGemma = model.fileName.contains("gemma")
            #expect((model.family == .gemma4) == isGemma)
        }
        // v0.8.0 offered models use calibrated Hybrid Edit; earlier Lighter stays plain.
        #expect(LlamaModel.best.fixProtocol == .hybridEdit(.gemma4Best))
        #expect(LlamaModel.fast.fixProtocol == .hybridEdit(.qwen35Fast))
        #expect(LlamaModel.tiny.fixProtocol == .hybridEdit(.qwen35Tiny))
        #expect(LlamaModel.lighter.fixProtocol == .plain)
        #expect(LlamaModel.best.fileName == "iris-gemma-4-e4b-it-v0.8-Q4_K_M.gguf")
        #expect(LlamaModel.best.revision.count == 40)
        #expect(LlamaModel.best.legacyFileNames == ["iris-gemma-4-e4b-it-Q4_K_M.gguf"])
    }

    @Test func engineErrorsMapToFailuresTheReaderCanActOn() {
        #expect(ModelFailure(llama: LlamaError.notDownloaded) == .notDownloaded)
        #expect(ModelFailure(llama: LlamaError.unavailable("no CPU variant")) == .other)
        #expect(ModelFailure(llama: LlamaError.loadFailed("bad file")) == .other)
        #expect(ModelFailure(llama: LlamaError.decodeFailed(IRIS_E_DECODE)) == .other)
        #expect(ModelFailure(llama: LlamaError.badDownload) == .other)
        #expect(ModelFailure(llama: ModelDownloadRoom(needed: "4.6 GB", free: "1.0 GB"))
            == .noRoom(needed: "4.6 GB", free: "1.0 GB"))
        #expect(ModelFailure(llama: URLError(.notConnectedToInternet)) == .offline)
        #expect(ModelFailure(llama: LlamaError.unavailable("x")).canRetry)
    }

    @Test func notesForEngineAndSessionErrors() {
        let draft = "i has a apple and it are red"
        #expect(ProblemNote(llama: LlamaError.decodeFailed(IRIS_E_DECODE), draft: draft) == ProblemNote(ModelFailure.other))
        #expect(ProblemNote(llama: LlamaError.loadFailed("x"), draft: draft) == ProblemNote(ModelFailure.other))
        #expect(ProblemNote(llama: LlamaError.notDownloaded, draft: draft) == ProblemNote(ModelFailure.notDownloaded))
        let tooLong = ProblemNote(RewriteError.tooLong(limit: Rewriter.maxInputCharacters), draft: draft)
        #expect(ProblemNote(llama: RewriteError.tooLong(limit: Rewriter.maxInputCharacters), draft: draft) == tooLong)
        #expect(ProblemNote(llama: LlamaSessionError.contextFull, draft: draft) == tooLong)
        #expect(ProblemNote(llama: LlamaSessionError.decodeFailed(-6), draft: draft) == ProblemNote(ModelFailure.other))
        #expect(ProblemNote(llama: CancellationError(), draft: draft) == .unknown)
    }

    @Test func shimStatusesBecomeSessionErrors() throws {
        try LlamaStatus.check(IRIS_OK)
        #expect(throws: LlamaSessionError.cancelled) { try LlamaStatus.check(IRIS_CANCELLED) }
        #expect(throws: LlamaSessionError.contextFull) { try LlamaStatus.check(IRIS_E_CONTEXT_FULL) }
        #expect(throws: LlamaSessionError.stateError) { try LlamaStatus.check(IRIS_E_STATE) }
        #expect(throws: LlamaSessionError.decodeFailed(IRIS_E_DECODE)) { try LlamaStatus.check(IRIS_E_DECODE) }
        #expect(throws: LlamaSessionError.decodeFailed(IRIS_E_NOMEM)) { try LlamaStatus.check(IRIS_E_NOMEM) }
        #expect(throws: LlamaSessionError.decodeFailed(IRIS_E_INTERNAL)) { try LlamaStatus.check(IRIS_E_INTERNAL) }
        do {
            try LlamaStatus.check(IRIS_E_INVALID)
            Issue.record("IRIS_E_INVALID didn't throw")
        } catch let LlamaSessionError.invalidArgument(message) {
            #expect(!message.isEmpty)
        }
    }

    @Test func whatACheckSeesIsWhatTheBrainKnows() {
        #expect(LlamaStatus.publicError(LlamaSessionError.cancelled) is CancellationError)
        #expect(LlamaStatus.publicError(LlamaSessionError.contextFull) as? RewriteError
            == .tooLong(limit: Rewriter.maxInputCharacters))
        #expect(LlamaStatus.publicError(LlamaSessionError.decodeFailed(IRIS_E_DECODE)) as? LlamaError
            == .decodeFailed(IRIS_E_DECODE))
        #expect(LlamaStatus.publicError(LlamaSessionError.stateError) as? LlamaError == .decodeFailed(IRIS_E_STATE))
        #expect(LlamaStatus.publicError(LlamaSessionError.invalidArgument("x")) as? LlamaError
            == .decodeFailed(IRIS_E_INVALID))
        #expect(LlamaStatus.publicError(RewriteError.emptyOutput) as? RewriteError == .emptyOutput)
        #expect(LlamaStatus.publicError(LlamaError.notDownloaded) as? LlamaError == .notDownloaded)
    }

    @Test func fixPromptsNeverCrossBetweenProtocols() {
        #expect(throws: CancellationError.self) { try LlamaGenerator.checkProtocol("fix-v2:1", model: .lighter) }
        #expect(throws: CancellationError.self) { try LlamaGenerator.checkProtocol("fix:1", model: .best) }
        #expect(throws: CancellationError.self) { try LlamaGenerator.checkProtocol("fix:1", model: .fast) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol("fix-v2:1", model: .best) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol("fix-v2:1", model: .tiny) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol("fix:1", model: .lighter) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol("friendly:1", model: .fast) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol(nil, model: .best) }

        // Explicit `GenerationModeKind` guards work without cacheKey prefix parsing.
        #expect(throws: CancellationError.self) { try LlamaGenerator.checkProtocol(modeKind: .editFix, model: .lighter) }
        #expect(throws: CancellationError.self) { try LlamaGenerator.checkProtocol(modeKind: .fix, model: .best) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol(modeKind: .editFix, model: .best) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol(modeKind: .fix, model: .lighter) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol(modeKind: .tone, model: .fast) }
        #expect(throws: Never.self) { try LlamaGenerator.checkProtocol(modeKind: .translate, model: .best) }
    }

    @Test func llamaLogLinesLoseTheirPaths() {
        let cases: [(String, String)] = [
            ("gguf_init_from_file: failed to open GGUF file '/Users/ada/Library/models/x.gguf' (No such file)\n",
             "gguf_init_from_file: failed to open GGUF file '<path>' (No such file)\n"),
            ("llama_model_load: error loading model: failed to load model from /var/tmp/a b/x.gguf\n",
             "llama_model_load: error loading model: failed to load model from <path>\n"),
            ("failed to open 'C:\\Users\\Ada Lovelace\\AppData\\Local\\Iris\\models\\x.gguf'\n",
             "failed to open '<path>'\n"),
            ("loading from C:/Users/Ada/models/x.gguf", "loading from <path>"),
            ("share \\\\server\\models\\x.gguf missing", "share <path>"),
            ("n_ctx / n_seq = 6144 / 1, 3/4 done, ratio 1/2\n", "n_ctx / n_seq = 6144 / 1, 3/4 done, ratio 1/2\n"),
            ("CPU : NEON = 1 | ARM_FMA = 1 |", "CPU : NEON = 1 | ARM_FMA = 1 |"),
            ("", ""),
        ]
        for (line, redacted) in cases {
            #expect(LlamaBackend.redactPaths(line) == redacted)
        }
    }

    @Test func eachFamilyGetsItsOwnSessionShape() {
        let budget = LlamaBudget.forMachine(memoryGB: 16, lightMode: false)
        let gemma = LlamaContextPlan.make(budget: budget, family: LlamaModel.best.family)
        let qwen = LlamaContextPlan.make(budget: budget, family: LlamaModel.fast.family)
        #expect(gemma.nUBatch == 128)
        #expect(qwen.nUBatch == 256)
        #expect(gemma.kvType == .q8_0)
        #expect(qwen.kvType == .q8_0)
        #expect(gemma.initialNCtx == 2048)
        #expect(qwen.initialNCtx == 2048)
        #expect(gemma.rollback == .attention)
        #expect(qwen.rollback == .checkpointReplay)
        for plan in [gemma, qwen] {
            #expect(plan.nOutputsMax <= plan.nUBatch)
            #expect(plan.nUBatch >= plan.nRsSeq + 2)
        }
    }
}

// MARK: - Safe mode

@Suite struct LoadingBreadcrumbTests {
    @Test func aStaleBreadcrumbMeansThisLoadSkipsRepacking() {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let crumb = LoadingBreadcrumb(modelsDirectory: dir)
        #expect(!crumb.crashedWithRepack(model: "tiny"))
        crumb.write(model: "tiny", repack: true)
        #expect(crumb.crashedWithRepack(model: "tiny"))
        #expect(!crumb.crashedWithRepack(model: "fast"))
        crumb.write(model: "tiny", repack: false)
        #expect(!crumb.crashedWithRepack(model: "tiny"))
        crumb.clear()
        #expect(!FileManager.default.fileExists(atPath: crumb.url.path))
    }

    @Test func theMarkNamesTheCardAndEveryLoadIsItsOwn() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let crumb = LoadingBreadcrumb(modelsDirectory: dir)
        crumb.write(model: "fast", repack: false, card: "abcd1234", commit: "aaaa1111bbbb")
        let first = try #require(crumb.read())
        #expect(first.gpu && first.card == "abcd1234" && first.commit == "aaaa1111bbbb" && !first.crashed)
        #expect(first.pid == Int(ProcessInfo.processInfo.processIdentifier))
        crumb.write(model: "fast", repack: false, card: "abcd1234", commit: "aaaa1111bbbb")
        #expect(crumb.read()?.id != first.id)
        crumb.write(model: "fast", repack: false)
        #expect(crumb.read()?.gpu == false)
        crumb.write(model: "fast", repack: false, card: "abcd1234", preparing: 3, commit: "aaaa1111bbbb")
        let preparing = try #require(crumb.read())
        #expect(preparing.pid == first.pid)
        #expect(preparing.preparing == 3 && preparing.card == "abcd1234" && preparing.id != nil && !preparing.gpu)
        #expect(!crumb.crashedWithRepack(model: "fast"))
    }

    // A process of its own really crashes, and the file says so afterwards. The file's name is
    // fixed: such a process can't be handed one.
    static let crashFile = FileManager.default.temporaryDirectory.appendingPathComponent("iris-crash-mark-test.txt")

    /// Makes the process about to crash like the helper, before it arms the mark. On Windows Swift Testing
    /// gives that process handlers of its own, which end it on the spot. The C runtime turns a fault into
    /// a SIGSEGV for whoever asked for one, before Windows gets to hand it to the mark, so the mark was
    /// never asked. Nobody asks in the helper.
    static func crashLikeTheHelper() {
        #if os(Windows)
        for sig in [SIGSEGV, SIGABRT] { _ = signal(sig, nil) }  // nil is SIG_DFL
        #endif
    }

    @Test func aCrashDuringALoadLeavesItsWord() async throws {
        defer { try? FileManager.default.removeItem(at: Self.crashFile) }
        try Data("model=fast\ngpu=1\n".utf8).write(to: Self.crashFile)
        await #expect(processExitsWith: .failure) {
            LoadingBreadcrumbTests.crashLikeTheHelper()
            iris_crash_mark_arm(LoadingBreadcrumbTests.crashFile.path)
            abort()
        }
        #expect(LlamaLoadMark(text: try String(contentsOf: Self.crashFile, encoding: .utf8))?.crashed == true)

        try Data("model=fast\ngpu=1\n".utf8).write(to: Self.crashFile)
        await #expect(processExitsWith: .failure) {
            LoadingBreadcrumbTests.crashLikeTheHelper()
            iris_crash_mark_arm(LoadingBreadcrumbTests.crashFile.path)
            UnsafeMutablePointer<Int>(bitPattern: 8)!.pointee = 1
        }
        #expect(LlamaLoadMark(text: try String(contentsOf: Self.crashFile, encoding: .utf8))?.crashed == true)

        // After the load it's nobody's business, and with the file gone nothing makes a new one.
        try Data("model=fast\ngpu=1\n".utf8).write(to: Self.crashFile)
        await #expect(processExitsWith: .failure) {
            LoadingBreadcrumbTests.crashLikeTheHelper()
            iris_crash_mark_arm(LoadingBreadcrumbTests.crashFile.path)
            iris_crash_mark_disarm()
            abort()
        }
        #expect(LlamaLoadMark(text: try String(contentsOf: Self.crashFile, encoding: .utf8))?.crashed == false)
        try FileManager.default.removeItem(at: Self.crashFile)
        await #expect(processExitsWith: .failure) {
            LoadingBreadcrumbTests.crashLikeTheHelper()
            iris_crash_mark_arm(LoadingBreadcrumbTests.crashFile.path)
            abort()
        }
        #expect(!FileManager.default.fileExists(atPath: Self.crashFile.path))
    }
}

// MARK: - Saved prefix states on disk

@Suite struct PrefixSnapshotStoreTests {
    static func store(_ dir: URL, model: LlamaModel = .tiny, maxFiles: Int = PrefixSnapshotStore.maxFiles,
                      maxBytes: Int64 = PrefixSnapshotStore.maxBytes) -> PrefixSnapshotStore {
        PrefixSnapshotStore(
            modelsDirectory: dir, model: model.rawValue, modelSHA256: model.sha256, kvType: .q8_0,
            rollback: .checkpointReplay, llamaCommit: LlamaPin.commit, maxFiles: maxFiles, maxBytes: maxBytes)
    }

    static func metadata(tokens: [Int32] = [1, 2, 3], nCtx: UInt32 = 6144) -> LlamaSnapshotMetadata {
        LlamaSnapshotMetadata(
            abiVersion: IRIS_LLAMA_ABI, llamaCommit: LlamaPin.commit, modelSHA256: LlamaModel.tiny.sha256,
            nCtx: nCtx, kvType: 1, nRsSeq: 0, swaFull: false, nSeqMax: 1,
            prefixTokenCount: UInt32(tokens.count), prefixTokensSHA256: LlamaPrefixPlanner.tokensSHA256(tokens))
    }

    static func files(_ store: PrefixSnapshotStore) -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: store.directory.path)) ?? []).sorted()
    }

    @Test func folderNamesTheModelSetupAndLlamaBuild() {
        let dir = URL(fileURLWithPath: "/tmp/models")
        let store = Self.store(dir)
        #expect(store.directory.lastPathComponent == "v1-tiny-23c7dc52-q8-ckpt-cd959bae")
        #expect(store.directory.deletingLastPathComponent().lastPathComponent == "prefix")
        let gemma = PrefixSnapshotStore(
            modelsDirectory: dir, model: "best", modelSHA256: LlamaModel.best.sha256, kvType: .f16,
            rollback: .attention, llamaCommit: LlamaPin.commit)
        #expect(gemma.directory.lastPathComponent == "v1-best-961bf313-f16-attn-cd959bae")
        let gemmaVk = PrefixSnapshotStore(
            modelsDirectory: dir, model: "best", modelSHA256: LlamaModel.best.sha256, kvType: .f16,
            rollback: .attention, llamaCommit: LlamaPin.commit, gpuOffload: true)
        #expect(gemmaVk.directory.lastPathComponent == "v1-best-961bf313-f16-attn-cd959bae-vk")
    }

    @Test func fileNamesAreSafeBoundedAndDistinct() {
        let a = PrefixSnapshotStore.fileName("fix:abc")
        let b = PrefixSnapshotStore.fileName("fix-abc")
        #expect(a != b)
        #expect(a.hasPrefix("fix-abc-") && a.hasSuffix(".irs"))
        let long = PrefixSnapshotStore.fileName(String(repeating: "ä/\\:*?", count: 200))
        #expect(long.count <= 80 + 1 + 8 + 4)
        for name in [a, b, long] {
            #expect(name.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == ".") })
        }
    }

    @Test func savesAtomicallyAndReadsBack() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = Self.store(dir)
        store.prepare()
        let blob = Data((0 ..< 10_000).map { UInt8(truncatingIfNeeded: $0 &* 31) })
        store.save(key: "fix-v2:42", metadata: Self.metadata(), blob: blob)
        store.flush()
        // One file, no temporary left behind, keyed by nCtx so dynamic tiers coexist.
        #expect(Self.files(store) == [PrefixSnapshotStore.fileName("fix-v2:42", nCtx: 6144)])
        let raw = try Data(contentsOf: store.fileURL(for: "fix-v2:42", nCtx: 6144))
        #expect(Array(raw.prefix(4)) == LlamaSnapshotEnvelope.magic)
        #expect(store.load(key: "fix-v2:42", expected: Self.metadata()) == blob)
        // Saving again replaces it whole.
        let other = Data(repeating: 7, count: 300)
        store.save(key: "fix-v2:42", metadata: Self.metadata(), blob: other)
        store.flush()
        #expect(store.load(key: "fix-v2:42", expected: Self.metadata()) == other)
        #expect(Self.files(store).count == 1)
        #expect(store.load(key: "never-saved", expected: Self.metadata()) == nil)
    }

    @Test func damagedOrMismatchedFilesAreDeletedWhenRead() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = Self.store(dir)
        store.prepare()
        store.flush()
        let blob = Data(repeating: 9, count: 2048)

        // Garbage.
        try Data("not a snapshot".utf8).write(to: store.fileURL(for: "garbage", nCtx: 6144))
        #expect(store.load(key: "garbage", expected: Self.metadata()) == nil)
        #expect(!FileManager.default.fileExists(atPath: store.fileURL(for: "garbage", nCtx: 6144).path))

        // Cut short.
        store.save(key: "short", metadata: Self.metadata(), blob: blob)
        store.flush()
        let whole = try Data(contentsOf: store.fileURL(for: "short", nCtx: 6144))
        try whole.prefix(whole.count - 10).write(to: store.fileURL(for: "short", nCtx: 6144))
        #expect(store.load(key: "short", expected: Self.metadata()) == nil)
        #expect(!FileManager.default.fileExists(atPath: store.fileURL(for: "short", nCtx: 6144).path))

        // A flipped byte in the state.
        store.save(key: "flipped", metadata: Self.metadata(), blob: blob)
        store.flush()
        var bytes = try Data(contentsOf: store.fileURL(for: "flipped", nCtx: 6144))
        bytes[bytes.count - 1] ^= 0xFF
        try bytes.write(to: store.fileURL(for: "flipped", nCtx: 6144))
        #expect(store.load(key: "flipped", expected: Self.metadata()) == nil)

        // Prefix tokens mismatch deletes only that nCtx file.
        store.save(key: "tokens", metadata: Self.metadata(), blob: blob)
        store.flush()
        #expect(store.load(key: "tokens", expected: Self.metadata(tokens: [1, 2, 4])) == nil)
        #expect(!FileManager.default.fileExists(atPath: store.fileURL(for: "tokens", nCtx: 6144).path))

        // Stepped context sizes (2048, 4096, 6144) coexist without deleting each other!
        let b2048 = Data(repeating: 2, count: 512)
        let b4096 = Data(repeating: 4, count: 512)
        let b6144 = Data(repeating: 6, count: 512)
        store.save(key: "fix-v2:stepped", metadata: Self.metadata(nCtx: 2048), blob: b2048)
        store.flush()
        #expect(store.load(key: "fix-v2:stepped", expected: Self.metadata(nCtx: 4096)) == nil)
        // Reading missing 4096 MUST NOT delete the warm 2048 snapshot!
        #expect(store.load(key: "fix-v2:stepped", expected: Self.metadata(nCtx: 2048)) == b2048)
        store.save(key: "fix-v2:stepped", metadata: Self.metadata(nCtx: 4096), blob: b4096)
        store.save(key: "fix-v2:stepped", metadata: Self.metadata(nCtx: 6144), blob: b6144)
        store.flush()
        #expect(store.load(key: "fix-v2:stepped", expected: Self.metadata(nCtx: 2048)) == b2048)
        #expect(store.load(key: "fix-v2:stepped", expected: Self.metadata(nCtx: 4096)) == b4096)
        #expect(store.load(key: "fix-v2:stepped", expected: Self.metadata(nCtx: 6144)) == b6144)
    }

    @Test func keepsTheTwentyMostRecentlyUsed() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = Self.store(dir)
        store.prepare()
        let base = Date().addingTimeInterval(-10_000)
        for i in 0 ..< 24 {
            store.save(key: "tone:\(i)", metadata: Self.metadata(), blob: Data(repeating: UInt8(i), count: 64))
            store.flush()
            try FileManager.default.setAttributes(
                [.modificationDate: base.addingTimeInterval(Double(i))],
                ofItemAtPath: store.fileURL(for: "tone:\(i)", nCtx: 6144).path)
        }
        // Pruned on every save: only the newest 20 of the first 24 survive their own saves.
        #expect(Self.files(store).count == 20)
        // Reading an old one makes it recent.
        #expect(store.load(key: "tone:4", expected: Self.metadata()) != nil)
        store.flush()
        store.save(key: "latest", metadata: Self.metadata(), blob: Data(repeating: 1, count: 64))
        store.flush()
        let kept = Set(Self.files(store))
        #expect(kept.count == 20)
        #expect(kept.contains(PrefixSnapshotStore.fileName("latest", nCtx: 6144)))
        #expect(kept.contains(PrefixSnapshotStore.fileName("tone:4", nCtx: 6144)))
        #expect(!kept.contains(PrefixSnapshotStore.fileName("tone:5", nCtx: 6144)))
        #expect(kept.contains(PrefixSnapshotStore.fileName("tone:23", nCtx: 6144)))
    }

    @Test func keepsWithinTheByteCapButAlwaysTheNewest() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let blob = Data(repeating: 3, count: 1000)
        let size = Int64(LlamaSnapshotEnvelope.encode(metadata: Self.metadata(), blob: blob).count)
        let store = Self.store(dir, maxBytes: size * 3)
        store.prepare()
        let base = Date().addingTimeInterval(-1000)
        for i in 0 ..< 5 {
            store.save(key: "k\(i)", metadata: Self.metadata(), blob: blob)
            store.flush()
            try FileManager.default.setAttributes(
                [.modificationDate: base.addingTimeInterval(Double(i))],
                ofItemAtPath: store.fileURL(for: "k\(i)", nCtx: 6144).path)
        }
        store.save(key: "k5", metadata: Self.metadata(), blob: blob)
        store.flush()
        #expect(Set(Self.files(store)) == Set(["k3", "k4", "k5"].map { PrefixSnapshotStore.fileName($0, nCtx: 6144) }))

        let tiny = Self.store(temporaryDirectory(), maxBytes: 1)
        defer { try? FileManager.default.removeItem(at: tiny.modelsDirectory) }
        tiny.save(key: "big", metadata: Self.metadata(), blob: blob)
        tiny.flush()
        #expect(Self.files(tiny) == [PrefixSnapshotStore.fileName("big", nCtx: 6144)])
    }

    @Test func prepareClearsStaleFoldersAndTheLegacySlots() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let fm = FileManager.default
        let prefix = dir.appendingPathComponent("prefix")
        for name in ["v1-tiny-00000000-q8-ckpt-oldbuild", "v1-tiny-23c7dc52-f16-ckpt-cd959bae", "v1-fast-84937207-q8-ckpt-cd959bae"] {
            try fm.createDirectory(at: prefix.appendingPathComponent(name), withIntermediateDirectories: true)
        }
        let slots = dir.appendingPathComponent("slots/tiny-471482240-q8kv-123")
        try fm.createDirectory(at: slots, withIntermediateDirectories: true)
        try Data("old".utf8).write(to: slots.appendingPathComponent("fix.bin"))

        let store = Self.store(dir)
        store.prepare()
        store.flush()
        let left = Set(try fm.contentsOfDirectory(atPath: prefix.path))
        #expect(left == [store.directory.lastPathComponent, "v1-fast-84937207-q8-ckpt-cd959bae"])
        #expect(!fm.fileExists(atPath: dir.appendingPathComponent("slots").path))

        // Settings' Delete removes every folder of that model only.
        PrefixSnapshotStore.removeAll(model: "tiny", modelsDirectory: dir)
        #expect(Set(try fm.contentsOfDirectory(atPath: prefix.path)) == ["v1-fast-84937207-q8-ckpt-cd959bae"])
        // Nothing there: nothing to do.
        PrefixSnapshotStore.removeAll(model: "best", modelsDirectory: temporaryDirectory())
    }

    /// A long draft on a PC short of memory leaves the session with fewer slots: the file saved with
    /// more is still good for Qwen on the processor, and must not be deleted for it.
    @Test func aStateFromAnotherSlotCountIsKeptWhereSlotsDontMatter() {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = Self.store(dir)
        let blob = Data(repeating: 6, count: 4096)
        var withFourSlots = Self.metadata(nCtx: 2048)
        withFourSlots.nSeqMax = 5
        store.save(key: "friendly:1", metadata: withFourSlots, blob: blob)
        store.flush()
        #expect(store.load(key: "friendly:1", expected: Self.metadata(nCtx: 2048), anySlotCount: true) == blob)
        store.flush()
        #expect(Self.files(store).count == 1)
        // Anywhere else it is refused and deleted, as it always was.
        #expect(store.load(key: "friendly:1", expected: Self.metadata(nCtx: 2048)) == nil)
        #expect(Self.files(store).isEmpty)
    }

    @Test func prepareClearsWhatAnUnfinishedWriteLeft() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = Self.store(dir)
        let blob = Data(repeating: 6, count: 4096)
        store.save(key: "whole", metadata: Self.metadata(), blob: blob)
        store.flush()
        for name in [".dat.nosync1a2b.tmp.Xy12Zw", "whole.irs.tmp"] {
            try Data(repeating: 1, count: 100).write(to: store.directory.appendingPathComponent(name))
        }
        store.prepare()
        store.flush()
        #expect(Self.files(store) == [PrefixSnapshotStore.fileName("whole", nCtx: 6144)])
        #expect(store.load(key: "whole", expected: Self.metadata()) == blob)
    }

    /// A full disk on Windows: the write fails and leaves what it had written.
    @Test func aSaveThatFailsLeavesNothingBehind() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = Self.store(dir)
        let blob = Data(repeating: 6, count: 4096)
        store.save(key: "whole", metadata: Self.metadata(), blob: blob)
        store.flush()
        store.queue.suspend()
        store.save(key: "no room", metadata: Self.metadata(), blob: blob)
        // A folder where the file belongs: the rename can't work, whatever the system.
        let place = store.directory.appendingPathComponent(PrefixSnapshotStore.fileName("no room", nCtx: 6144))
        try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
        try blob.write(to: place.appendingPathComponent("in the way"))
        try blob.write(to: store.directory.appendingPathComponent(".dat.nosync1a2b.tmp.Xy12Zw"))
        store.queue.resume()
        store.flush()
        #expect(Self.files(store) == [PrefixSnapshotStore.fileName("whole", nCtx: 6144)])
        #expect(store.load(key: "whole", expected: Self.metadata()) == blob)
    }

    /// Six tones stepped through while the disk doesn't answer: only `maxWaiting` states stay in
    /// memory, nobody waits, and saving works again as soon as the disk does.
    @Test func aStuckDiskHoldsFewStatesAndRecovers() {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = Self.store(dir)
        store.queue.suspend()
        for i in 0 ..< 6 { store.save(key: "tone:\(i)", metadata: Self.metadata(), blob: Data(repeating: 1, count: 64)) }
        store.queue.resume()
        store.flush()
        #expect(Set(Self.files(store)) == Set((0 ..< PrefixSnapshotStore.maxWaiting).map {
            PrefixSnapshotStore.fileName("tone:\($0)", nCtx: 6144)
        }))
        store.save(key: "tone:5", metadata: Self.metadata(), blob: Data(repeating: 1, count: 64))
        store.flush()
        #expect(Self.files(store).count == PrefixSnapshotStore.maxWaiting + 1)
    }

    @Test func aWriteQueuedBeforeDrainLandsBeforeItReturns() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = Self.store(dir)
        store.prepare()
        store.save(key: "late", metadata: Self.metadata(), blob: Data(repeating: 5, count: 4096))
        await store.drain()
        #expect(FileManager.default.fileExists(atPath: store.fileURL(for: "late", nCtx: 6144).path))
        // So Delete after unload finds it and nothing recreates the folder afterwards.
        PrefixSnapshotStore.removeAll(model: "tiny", modelsDirectory: dir)
        await store.drain()
        #expect(!FileManager.default.fileExists(atPath: store.directory.path))
    }
}

// MARK: - The C shim, in either build

@Suite struct CIrisLlamaShimTests {
    @Test func abiVersionIsTheHeadersOne() {
        #expect(iris_abi_version() == IRIS_LLAMA_ABI)
        #expect(IRIS_LLAMA_ABI == 5)
    }

    @Test func gpuInfoIsNullSafeAndEveryModelCanBePlanned() {
        iris_backend_gpu_info(nil)
        var info = iris_gpu_info()
        info.available = true
        info.kind = IRIS_GPU_DISCRETE
        if iris_has_llama() == 0 {
            iris_backend_gpu_info(&info)
            #expect(!info.available)
            #expect(info.kind == IRIS_GPU_NONE)
        }

        // Every shipped model carries positive layer count, KV and prefix-slot estimates for VRAM planning.
        for m in LlamaModel.allCases {
            #expect(m.layerCount > 0)
            #expect(m.kvEstimateBytes(for: .f16) > 0)
            #expect(m.kvEstimateBytes(for: .q8_0) > 0)
            #expect(m.kvEstimateBytes(for: .q8_0) <= m.kvEstimateBytes(for: .f16))
            #expect(m.kvEstimateBytes(for: .q8_0, nCtx: 2048) < m.kvEstimateBytes(for: .q8_0, nCtx: 6144))
            if m.family == .gemma4 {
                // Full-SWA mode scales all sliding-window layers with nCtx (critical for VRAM planning).
                #expect(m.kvEstimateBytes(for: .q8_0, nCtx: 6144, swaFull: true) > m.kvEstimateBytes(for: .q8_0, nCtx: 6144, swaFull: false))
                #expect(m.kvEstimateBytes(for: .q8_0, nCtx: 2048, swaFull: true) < m.kvEstimateBytes(for: .q8_0, nCtx: 6144, swaFull: true))
            }
            #expect(m.perSlotBytes > 0)
            #expect(m.perSlotBytes(for: .q8_0) <= m.perSlotBytes(for: .f16))
        }

        // Weak-CPU recommendation propagates into `LlamaModel.starting(...)`.
        #expect(LlamaModel.starting(onDisk: { _ in false }, memoryGB: 8, logicalCores: 2, hasAVX2: true) == .tiny)
        #expect(LlamaModel.starting(onDisk: { _ in false }, memoryGB: 16, logicalCores: 8, hasAVX2: false) == .tiny)
        #expect(LlamaModel.starting(onDisk: { _ in false }, memoryGB: 8, logicalCores: 4, physicalCores: 4, hasAVX2: true) == .fast)
        // Existing model on disk is preserved even when hardware recommends Tiny.
        #expect(LlamaModel.starting(onDisk: { $0 == .fast }, memoryGB: 8, logicalCores: 2, hasAVX2: false) == .fast)

        // Slot snapshot C entry points are null-safe in both stub and real builds.
        #expect(iris_session_slot_snapshot_size(nil, 1) == 0)
        var written = 99
        var buf = [UInt8](repeating: 0, count: 8)
        let st = buf.withUnsafeMutableBytes { raw in
            iris_session_slot_snapshot(nil, 1, raw.bindMemory(to: UInt8.self).baseAddress, 8, &written)
        }
        #expect(st != IRIS_OK)
        #expect(written == 0)
    }

    @Test func warmupCachePersistsAndInvalidatesPerBackendHash() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let cache = WarmupCache(modelsDirectory: dir)
        let k1 = WarmupCache.backendHash(
            backend: "haswell: AVX2 | Vulkan0 (RTX 4060)", usingGPU: true, gpuLayers: 43,
            kvType: .q8_0, repack: false)
        let k2 = WarmupCache.backendHash(
            backend: "haswell: AVX2 | Vulkan0 (RTX 4060)", usingGPU: true, gpuLayers: 43,
            kvType: .f16, repack: false)
        #expect(k1 != k2)
        #expect(cache.load(modelSHA256: LlamaModel.best.sha256, backendKey: k1) == nil)

        let entry = WarmupCache.Entry(prefillTokPerSec: 1240.5, decodeTokPerSec: 88.2, maxDraft: 24)
        cache.save(modelSHA256: LlamaModel.best.sha256, backendKey: k1, entry: entry)
        let loaded = try #require(cache.load(modelSHA256: LlamaModel.best.sha256, backendKey: k1))
        #expect(abs(loaded.prefillTokPerSec - entry.prefillTokPerSec) < 0.05)
        #expect(abs(loaded.decodeTokPerSec - entry.decodeTokPerSec) < 0.05)
        #expect(loaded.maxDraft == 24)
        // Different KV type or backend hash misses cleanly.
        #expect(cache.load(modelSHA256: LlamaModel.best.sha256, backendKey: k2) == nil)
        // Corrupt file is rejected cleanly.
        try Data("garbage\n".utf8).write(to: cache.url(modelSHA256: LlamaModel.best.sha256, backendKey: k1))
        #expect(cache.load(modelSHA256: LlamaModel.best.sha256, backendKey: k1) == nil)
    }

    @Test func warmupCacheMeasuresAgainAfterASpeedChange() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let cache = WarmupCache(modelsDirectory: dir)
        let key = WarmupCache.backendHash(
            backend: "haswell: AVX2", usingGPU: false, gpuLayers: 0, kvType: .q8_0, repack: true)
        let file = cache.url(modelSHA256: LlamaModel.best.sha256, backendKey: key)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        // Written by a build from before Windows kept its worker threads awake between tokens:
        // decode reads 5x too slow, which would size drafts far too large.
        try Data("v1 439.34 27.86 7\n".utf8).write(to: file)
        #expect(cache.load(modelSHA256: LlamaModel.best.sha256, backendKey: key) == nil)

        cache.save(
            modelSHA256: LlamaModel.best.sha256, backendKey: key,
            entry: .init(prefillTokPerSec: 546, decodeTokPerSec: 150, maxDraft: 4))
        let text = try String(contentsOf: file, encoding: .utf8)
        #expect(text.hasPrefix(WarmupCache.formatVersion + " "))
        #expect(cache.load(modelSHA256: LlamaModel.best.sha256, backendKey: key)?.maxDraft == 4)
    }

    @Test func aPreparedCardIsRemembered() throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        func file(key: String = "k", in folder: URL) -> CardPreparationFile {
            CardPreparationFile(folder: folder, modelSHA256: LlamaModel.tiny.sha256, backendKey: key)
        }
        let new = CardPreparation.Record(driver: "one")
        let card = file(in: dir)
        #expect(card.record == .init())
        card.remember(new.begun)   // closed in the middle: the next start knows
        #expect(file(in: dir).record == new.begun)
        card.remember(new.done)
        #expect(file(in: dir).record == new.done)
        #expect(file(key: "another card", in: dir).record == .init())
        try Data("garbage".utf8).write(to: card.url)
        #expect(card.record == .init())

        #expect(CardPreparationFile.folder(env: [:], modelsDirectory: dir) == dir)
        #expect(CardPreparationFile.folder(env: ["LOCALAPPDATA": "/local"], modelsDirectory: dir).path == "/local/Iris")
    }

    /// The card filled up or went away in the middle, and the model has no session left: a load that
    /// says it's ready then answers nothing. Every other failure goes on as before.
    @Test func aPreparationThatCostTheModelItsSessionIsNotPassedOver() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        struct Failed: Error {}
        let file = CardPreparationFile(folder: dir, modelSHA256: "m", backendKey: "k")
        let new = CardPreparation.Record(driver: "one")

        try await file.during(new, isAlive: { true }) { throw Failed() }
        #expect(file.record == new.begun)
        await #expect(throws: Failed.self) {
            try await file.during(new, isAlive: { false }) { throw Failed() }
        }
        #expect(file.record == new.begun)   // so it isn't tried for ever

        file.remember(new)
        await #expect(throws: CancellationError.self) {
            try await file.during(new, isAlive: { true }) { throw CancellationError() }
        }
        #expect(file.record == new)
        await #expect(throws: CancellationError.self) {   // another helper finished it meanwhile
            try await file.during(new, isAlive: { true }) {
                file.remember(new.done)
                throw CancellationError()
            }
        }
        #expect(file.record == new.done)

        file.remember(new)
        try await file.during(new, isAlive: { true }) { #expect(file.record == new.begun) }
        #expect(file.record == new.done)
    }

    /// One that ends the helper would end it again at every start, with nothing to say so.
    @Test func aCardIsNotPreparedWhenThatCannotBeNoted() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let blocked = dir.appendingPathComponent("a file")
        try Data("x".utf8).write(to: blocked)
        var ran = false
        try await CardPreparationFile(folder: blocked, modelSHA256: "m", backendKey: "k")
            .during(.init(driver: "one"), isAlive: { true }) { ran = true }
        #expect(!ran)
    }

    /// A runtime that broke still holds the whole model in memory on its thread. Dropping it without
    /// ending that left the model there for good, beside the next one.
    @Test func aBrokenRuntimeIsLetGoOfBeforeTheNextLoad() async {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let budget = LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true)
        let runtime = LlamaRuntime(
            model: .tiny, budget: budget, plan: LlamaContextPlan.make(budget: budget, family: LlamaModel.tiny.family),
            modelsDirectory: dir, systemMemoryGB: 8, lightMode: true, gpuOverride: .off, prefixSlotsOverride: nil,
            idleShrinkDelay: .seconds(60))
        let engine = LlamaEngine()
        await engine.pretendLoaded(runtime)
        #expect(!runtime.isClosing)
        runtime.markUnhealthy()
        _ = try? await engine.ready()   // no model to load here: only what becomes of the broken one counts
        await engine.unload()
        #expect(runtime.isClosing)
    }

    /// `CardPreparation.shapes` follows how this llama.cpp picks its programs. When the pin moves,
    /// look at `CardPreparation.exactSizes` again, and only then change this. On a real card,
    /// `GGML_VK_PIPELINE_STATS=_` names every program as it's built: none after "ready" is right.
    @Test func whatACardIsPreparedForWasCountedAgainstThisLlama() {
        #expect(LlamaPin.tag == "b12110")
    }

    @Test func sha256MatchesIrisCoresForEveryLength() {
        var generator = SystemRandomNumberGenerator()
        for length in Array(0 ... 130) + [1000, 4096, 65_537] {
            let bytes = (0 ..< length).map { _ in UInt8.random(in: 0 ... 255, using: &generator) }
            var out = [UInt8](repeating: 0, count: 32)
            bytes.withUnsafeBytes { iris_sha256($0.baseAddress, $0.count, &out) }
            #expect(out == IrisSHA256.hash(bytes), "length \(length)")
        }
        var abc = [UInt8](repeating: 0, count: 32)
        iris_sha256("abc", 3, &abc)
        #expect(IrisSHA256.hex(abc) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        var empty = [UInt8](repeating: 0, count: 32)
        iris_sha256(nil, 0, &empty)
        #expect(IrisSHA256.hex(empty) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    }

    @Test func swiftPinMatchesScriptsPin() throws {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let text = try String(contentsOf: root.appendingPathComponent("scripts/llama/PIN"), encoding: .utf8)
        var pin: [String: String] = [:]
        for line in text.split(whereSeparator: \.isNewline) where !line.hasPrefix("#") {
            let parts = line.split(separator: "=", maxSplits: 1).map {
                $0.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            if parts.count == 2 { pin[parts[0]] = parts[1] }
        }
        #expect(LlamaPin.tag == pin["LLAMA_TAG"])
        #expect(LlamaPin.commit == pin["LLAMA_COMMIT"])
    }

    @Test func nullAndInvalidHandlesAreRefusedNotCrashed() {
        #expect(iris_session_is_dirty(nil))
        #expect(iris_session_n_past(nil) == -1)
        #expect(iris_session_rollback_kind(nil) == IRIS_ROLLBACK_UNSUPPORTED)
        #expect(!iris_cancel_fired(nil))
        iris_cancel_fire(nil)
        iris_cancel_free(nil)
        iris_model_free(nil)
        iris_session_free(nil)
        var loaded: OpaquePointer?
        #expect(iris_model_load(nil, &loaded) == IRIS_E_INVALID || iris_has_llama() == 0)
        #expect(loaded == nil)
        #expect(iris_session_clear(nil) != IRIS_OK)
        #expect(iris_session_trim(nil, 0) != IRIS_OK)
        #expect(iris_session_prefix_slots(nil) == 0)
        #expect(iris_session_retired_pickers(nil) == 0)
        #expect(iris_session_slot_save(nil, 1) != IRIS_OK)
        #expect(iris_session_slot_load(nil, 1, 1) != IRIS_OK)
        #expect(iris_session_slot_clear(nil, 1) != IRIS_OK)
        var left: Int32 = 0
        #expect(iris_session_prepare(nil, nil, nil, 3, 4, nil, &left) != IRIS_OK)
        #expect(left == 3)
        #expect(iris_session_prepare(nil, nil, nil, -3, 4, nil, &left) != IRIS_OK)
        #expect(left == 0)
        var driver = [CChar](repeating: 1, count: 32)
        iris_backend_gpu_driver(&driver, driver.count)   // no card in the tests: nothing to say
        #expect(String(cString: driver).isEmpty)
        iris_backend_gpu_driver(nil, 0)
    }

    @Test(.enabled(if: iris_has_llama() == 0)) func theStubSaysUnavailableEverywhere() async {
        var desc = [CChar](repeating: 0, count: 64)
        #expect(iris_backend_init(nil, nil, &desc, desc.count) == IRIS_E_UNAVAILABLE)
        #expect(!String(cString: iris_last_error()).isEmpty)
        let result = await LlamaEngine.selftest()
        #expect(!result.ok)
        #expect(!result.hasLlama)
        #expect(result.abi == Int(IRIS_LLAMA_ABI))
        #expect(result.error != nil)
        await #expect(throws: LlamaError.self) {
            _ = try await LlamaRuntime.start(
                model: .tiny, budget: .forMachine(memoryGB: 8, lightMode: true), modelsDirectory: temporaryDirectory())
        }
    }
}

// MARK: - The real llama.cpp

@Suite(.enabled(if: iris_has_llama() != 0)) struct RealBackendTests {
    @Test func backendLoadsTheCPUBackendOnceAndDescribesIt() {
        let dir = LlamaBackend.libraryDirectory
        var desc = [CChar](repeating: 0, count: 512)
        #expect(iris_backend_init(dir, nil, &desc, desc.count) == IRIS_OK)
        let first = String(cString: desc)
        #expect(!first.isEmpty)
        #expect(first.contains(":"))
        var again = [CChar](repeating: 0, count: 512)
        #expect(iris_backend_init(dir, nil, &again, again.count) == IRIS_OK)
        #expect(String(cString: again) == first)
        // A short buffer gets a truncated, terminated copy.
        var short = [CChar](repeating: 0x7F, count: 4)
        #expect(iris_backend_init(dir, nil, &short, short.count) == IRIS_OK)
        #expect(short[3] == 0)
    }

    @Test func selftestPasses() async {
        let result = await LlamaEngine.selftest()
        #expect(result.ok)
        #expect(result.hasLlama)
        #expect(result.abi == Int(IRIS_LLAMA_ABI))
        #expect(!result.backend.isEmpty)
        #expect(result.error == nil)
    }

    @Test func aMissingModelFileFailsCleanlyWithoutItsPath() async {
        let path = temporaryDirectory().appendingPathComponent("secret-folder/nothing-here.gguf").path
        let result = await LlamaEngine.selftest(modelPath: path)
        #expect(!result.ok)
        #expect(result.hasLlama)
        #expect(!result.backend.isEmpty)
        let error = result.error ?? ""
        #expect(!error.isEmpty)
        #expect(!error.contains("secret-folder"))
    }

    @Test func aFileThatIsNotAModelFailsCleanly() async throws {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("garbage.gguf")
        try Data(repeating: 0x41, count: 4096).write(to: file)
        let result = await LlamaEngine.selftest(modelPath: file.path)
        #expect(!result.ok)
        #expect(result.error != nil)
    }

    @Test func theRuntimeRefusesAMissingModelAndLeavesNoBreadcrumb() async {
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        do {
            _ = try await LlamaRuntime.start(
                model: .tiny, budget: .forMachine(memoryGB: 16, lightMode: false),
                file: dir.appendingPathComponent("missing.gguf"), modelsDirectory: dir)
            Issue.record("a missing model loaded")
        } catch let LlamaError.loadFailed(message) {
            #expect(!message.isEmpty)
        } catch {
            Issue.record("unexpected \(error)")
        }
        #expect(!FileManager.default.fileExists(atPath: dir.appendingPathComponent("loading.breadcrumb").path))
    }
}

// MARK: - A real model, end to end (opt-in)

/// Set IRIS_LLAMA_TEST_GGUF to one of Iris's model files (e.g. ~/.cache/iris-gguf/
/// iris-gemma-4-e2b-it-Q4_K_M.gguf) to run a short Fix through the whole runtime: load, warm-up,
/// a fresh prefix, a restored one, cancelling mid-answer, prewarm, unload.
@Suite(.enabled(if: iris_has_llama() != 0 && ProcessInfo.processInfo.environment["IRIS_LLAMA_TEST_GGUF"] != nil),
       .serialized)
struct EndToEndTests {
    static var file: URL { URL(fileURLWithPath: ProcessInfo.processInfo.environment["IRIS_LLAMA_TEST_GGUF"] ?? "") }

    static func collect(_ stream: AsyncThrowingStream<TextStreamEvent, Error>) async throws -> (String, Bool) {
        var text = ""
        var truncated = false
        for try await event in stream {
            switch event {
            case .text(let piece): text += piece
            case .truncated: truncated = true
            }
        }
        return (text, truncated)
    }

    @Test func aFixRunsRestoresItsPrefixAndStopsWhenCancelled() async throws {
        let model = try #require(LlamaModel.allCases.first { $0.fileName == Self.file.lastPathComponent })
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let runtime = try await LlamaRuntime.start(
            model: model, budget: .forMachine(memoryGB: 16, lightMode: true), file: Self.file, modelsDirectory: dir)
        #expect(runtime.isAlive)
        #expect(!FileManager.default.fileExists(atPath: dir.appendingPathComponent("loading.breadcrumb").path))

        let editFix = model.fixProtocol != .plain
        let key = editFix ? "fix-v2:e2e" : "fix:e2e"
        let turns = Prompts.fixTurns(for: "i has a apple and it are red", editFix: editFix)

        let (first, _) = try await Self.collect(runtime.stream(
            turns: turns, temperature: 0, maxTokens: 24, cacheKey: key, logitBiases: [], sectionTokenId: nil))
        #expect(!first.isEmpty)
        runtime.store.flush()
        let saved = (try? FileManager.default.contentsOfDirectory(atPath: runtime.store.directory.path)) ?? []
        #expect(saved.contains(PrefixSnapshotStore.fileName(key, nCtx: UInt32(LlamaContextPlan.initialDynamicContextTokens))))

        // The same request from the saved prefix gives the same greedy answer.
        let (second, _) = try await Self.collect(runtime.stream(
            turns: turns, temperature: 0, maxTokens: 24, cacheKey: key, logitBiases: [], sectionTokenId: nil))
        #expect(second == first)

        // Cut short at a token limit.
        let (_, truncated) = try await Self.collect(runtime.stream(
            turns: turns, temperature: 0, maxTokens: 2, cacheKey: key, logitBiases: [], sectionTokenId: nil))
        #expect(truncated)

        // Cancelling a long answer after its first words frees the worker at once (the check's
        // task is cancelled, as the rewriter's timeouts and the brain's `cancel` do).
        let long = Prompts.toneTurns(
            for: String(repeating: "please send me the report by friday so we can review it together. ", count: 20),
            mode: Mode(id: "friendly", label: "Friendly", instruction: "Warm and casual."))
        let firstWords = Gate()
        let consumer = Task {
            for try await _ in runtime.stream(
                turns: long, temperature: 0, maxTokens: 400, cacheKey: "friendly:e2e", logitBiases: [],
                sectionTokenId: nil
            ) { firstWords.open() }
        }
        #expect(await firstWords.waitAsync(60))
        let cancelledAt = Date()
        consumer.cancel()
        // A cancelled reader's loop just ends (or throws CancellationError): either way it's over.
        _ = try? await consumer.value
        let (afterCancel, _) = try await Self.collect(runtime.stream(
            turns: turns, temperature: 0, maxTokens: 24, cacheKey: key, logitBiases: [], sectionTokenId: nil))
        #expect(afterCancel == first)
        // Stepping on doesn't lose the tone's prompt: on the processor it is saved during its first answer.
        if model.family == .qwen35, !runtime.usingGPU {
            runtime.store.flush()
            let kept = (try? FileManager.default.contentsOfDirectory(atPath: runtime.store.directory.path)) ?? []
            #expect(kept.contains(PrefixSnapshotStore.fileName("friendly:e2e", nCtx: UInt32(LlamaContextPlan.initialDynamicContextTokens))))
        }
        let sinceCancel = Date().timeIntervalSince(cancelledAt)
        print("e2e: next answer \(Int(sinceCancel * 1000)) ms after cancelling a 400-token one")

        // A tone warmed ahead is saved without any of the draft.
        let tone = Prompts.toneTurns(for: "x", mode: Mode(id: "formal", label: "Formal", instruction: "Polished."))
        await runtime.prewarm(turns: tone, cacheKey: "formal:e2e")
        runtime.store.flush()
        let afterPrewarm = (try? FileManager.default.contentsOfDirectory(atPath: runtime.store.directory.path)) ?? []
        #expect(afterPrewarm.contains(PrefixSnapshotStore.fileName("formal:e2e", nCtx: UInt32(LlamaContextPlan.initialDynamicContextTokens))))

        await runtime.shutdown()
        #expect(!runtime.isAlive)
        await #expect(throws: CancellationError.self) {
            _ = try await Self.collect(runtime.stream(
                turns: turns, temperature: 0, maxTokens: 4, cacheKey: key, logitBiases: [], sectionTokenId: nil))
        }
    }

    /// Prompt lookup on a real model: a mostly-correct draft is copied, so its guesses are taken
    /// (accepted > 0 through `iris_session_verify` and the rollback of the rejected tail), and the
    /// answer is exactly the one the same prompt gives without lookup (a non-Fix key passes
    /// through, one token per decode).
    @Test func promptLookupAcceptsGuessesAndNeverChangesTheAnswer() async throws {
        let model = try #require(LlamaModel.allCases.first { $0.fileName == Self.file.lastPathComponent })
        let dir = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let runtime = try await LlamaRuntime.start(
            model: model, budget: .forMachine(memoryGB: 16, lightMode: true), file: Self.file, modelsDirectory: dir)
        // Shut down before the next test loads a model of its own, whatever happens here.
        var failure: Error?
        do { try await Self.lookupChecks(runtime: runtime, model: model) } catch { failure = error }
        await runtime.shutdown()
        if let failure { throw failure }
    }

    static func lookupChecks(runtime: LlamaRuntime, model: LlamaModel) async throws {
        let editFix = model.fixProtocol != .plain
        let draft = "Thanks for sending the report yesterday. I read it carefully and i think the numbers in the "
            + "second table are correct, but the chart on page three is missing it's label, so could you add "
            + "one before the meeting on friday?"
        let turns = Prompts.fixTurns(for: draft, editFix: editFix)
        let fixKey = editFix ? "fix-v2:lookup" : "fix:lookup"

        let (withLookup, _) = try await collect(runtime.stream(
            turns: turns, temperature: 0, maxTokens: 96, cacheKey: fixKey, logitBiases: [], sectionTokenId: nil))
        let lookup = try #require(try await runtime.lastGenerationStats())
        let (without, _) = try await collect(runtime.stream(
            turns: turns, temperature: 0, maxTokens: 96, cacheKey: "plain:lookup", logitBiases: [],
            sectionTokenId: nil))
        let passthrough = try #require(try await runtime.lastGenerationStats())

        print("e2e: lookup \(lookup.pldAccepted)/\(lookup.pldDrafted) in \(lookup.pldRounds) rounds, "
            + "\(lookup.emittedTokens) vs \(passthrough.emittedTokens) tokens"
            + (lookup.pldPassthroughReason.map { " (\($0))" } ?? ""))
        #expect(!withLookup.isEmpty)
        #expect(withLookup == without)
        #expect(lookup.emittedTokens == passthrough.emittedTokens)
        #expect(passthrough.pldPassthroughReason == "not_fix")
        #expect(passthrough.pldRounds == 0)
        if !editFix {
            // A whole corrected copy of the draft: most of it is guessed right.
            #expect(lookup.pldRounds > 0)
            #expect(lookup.pldAccepted > 0)
        }
    }

    /// What a load does on a graphics card, on the processor: the session answers as if it had never
    /// happened, all of it runs whether side by side or not, and cancelling stops it.
    @Test func preparingChangesNoAnswerAndCanBeStopped() throws {
        _ = try LlamaBackend.initialize()
        var loaded: OpaquePointer?
        let status = Self.file.path.withCString { path in
            var params = iris_model_params(
                path: path, repack: false, vocab_only: false, n_gpu_layers: 0, host_per_layer_embd: false, cancel: nil)
            return iris_model_load(&params, &loaded)
        }
        #expect(status == IRIS_OK)
        let model = try #require(loaded)
        defer { iris_model_free(model) }
        func params(context: UInt32, batch: UInt32) -> iris_session_params {
            iris_session_params(
                n_ctx: context, n_ubatch: batch, n_outputs_max: 16, n_threads: 0, n_threads_batch: 0,
                kv_type: LlamaKVType.f16.rawValue, n_rs_seq: 0, n_prefix_slots: 1, offload_kqv: false,
                swa_full: false, keep_logits: false)
        }
        var own = params(context: 2048, batch: 256)
        var created: OpaquePointer?
        #expect(iris_session_new(model, &own, &created) == IRIS_OK)
        let session = try #require(created)
        defer { iris_session_free(session) }

        func answer() -> [Int32] {
            let prompt = (0 ..< 40).map { Int32(1000 + $0 * 37) }
            var next: Int32 = 0
            #expect(iris_session_clear(session) == IRIS_OK)
            #expect(iris_session_prefill(session, prompt, 40, nil, &next) == IRIS_OK)
            var out = [next]
            for _ in 0 ..< 12 {
                #expect(iris_session_step(session, next, nil, &next) == IRIS_OK)
                out.append(next)
            }
            return out
        }
        let before = answer()
        // A few shapes of each kind: the whole list is a graphics card's work, minutes of a processor's.
        let shapes = [
            iris_shape(read: 24, guess: 0, held_back: false, goes_on: false),
            iris_shape(read: 8, guess: 3, held_back: false, goes_on: true),
            iris_shape(read: 1, guess: 0, held_back: true, goes_on: false),
            iris_shape(read: 1, guess: 1, held_back: false, goes_on: false),
            iris_shape(read: 1, guess: 6, held_back: false, goes_on: false),
        ]
        var helper = params(context: 32, batch: 16)
        helper.n_prefix_slots = 0
        for atOnce: Int32 in [1, 3] {
            var left: Int32 = -1
            #expect(iris_session_prepare(session, &helper, shapes, Int32(shapes.count), atOnce, nil, &left) == IRIS_OK)
            #expect(left == 0)
            #expect(!iris_session_is_dirty(session))
            #expect(iris_session_n_past(session) == 0)
            #expect(answer() == before)
        }
        let token = CancelToken()
        token.fire()
        var left: Int32 = -1
        #expect(iris_session_prepare(session, &helper, shapes, Int32(shapes.count), 3, token.raw, &left) == IRIS_CANCELLED)
        #expect(left == Int32(shapes.count))
        #expect(answer() == before)
        // More than the session holds is refused before anything runs.
        let tooLong = [iris_shape(read: 2048, guess: 0, held_back: false, goes_on: false)]
        #expect(iris_session_prepare(session, &helper, tooLong, 1, 1, nil, &left) == IRIS_E_INVALID)
        #expect(answer() == before)
    }

    /// Persistent multi-tone KV/recurrent slots on a real model (`IRIS_LLAMA_ABI == 3`):
    /// saves two distinct tone prefixes into slots 1 and 2, verifies slot_load produces bit-exact
    /// greedy outputs when switching back and forth, and verifies warmup leaves slots intact.
    @Test func persistentPrefixSlotsRoundTripExactGreedyOutputOnRealModel() throws {
        let model = try #require(LlamaModel.allCases.first { $0.fileName == Self.file.lastPathComponent })
        _ = try LlamaBackend.initialize()
        var loaded: OpaquePointer?
        let loadStatus = Self.file.path.withCString { cPath in
            var mp = iris_model_params(
                path: cPath, repack: false, vocab_only: false,
                n_gpu_layers: 0, host_per_layer_embd: false, cancel: nil)
            return iris_model_load(&mp, &loaded)
        }
        #expect(loadStatus == IRIS_OK)
        let rawModel = try #require(loaded)
        defer { iris_model_free(rawModel) }

        var sp = iris_session_params(
            n_ctx: 2048, n_ubatch: 256, n_outputs_max: 16, n_threads: 0, n_threads_batch: 0,
            kv_type: LlamaKVType.f16.rawValue, n_rs_seq: 0, n_prefix_slots: 2,
            offload_kqv: false, swa_full: false, keep_logits: false)
        var created: OpaquePointer?
        #expect(iris_session_new(rawModel, &sp, &created) == IRIS_OK)
        let rawSession = try #require(created)
        defer { iris_session_free(rawSession) }
        #expect(iris_session_prefix_slots(rawSession) == 2)

        let session = CLLamaTokenSession(model: rawModel, session: rawSession, nCtx: 2048)
        let fixTurns = Prompts.fixTurns(for: "i has a apple", editFix: model.fixProtocol != .plain)
        let proTurns = Prompts.toneTurns(
            for: "i has a apple",
            mode: Mode(id: "formal", label: "Formal", instruction: "Polished and concise."))
        let fixPlan = try #require(try LlamaPrefixPlanner.plan(turns: fixTurns, family: model.family) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let proPlan = try #require(try LlamaPrefixPlanner.plan(turns: proTurns, family: model.family) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        })

        // Populate slot 1 (Fix) and slot 2 (Formal) and capture baseline greedy outputs.
        var fixBaseline = ""
        let reqFix = LlamaGenerationRequest(
            turns: fixTurns, family: model.family, temperature: 0, maxTokens: 12,
            cacheKey: "fix:slot-e2e", pldEnabled: false)
        let reqPro = LlamaGenerationRequest(
            turns: proTurns, family: model.family, temperature: 0, maxTokens: 12,
            cacheKey: "formal:slot-e2e", pldEnabled: false)

        _ = try LlamaGenerationDriver.generate(
            session: session, request: reqFix, prefixPlan: fixPlan, existingSnapshot: nil,
            onPrefixReady: { #expect(session.savePrefixSlot(1)) },
            onCapturedSnapshot: nil,
            onEvent: { if case .text(let s) = $0 { fixBaseline += s } })

        var proBaseline = ""
        _ = try LlamaGenerationDriver.generate(
            session: session, request: reqPro, prefixPlan: proPlan, existingSnapshot: nil,
            onPrefixReady: { #expect(session.savePrefixSlot(2)) },
            onCapturedSnapshot: nil,
            onEvent: { if case .text(let s) = $0 { proBaseline += s } })

        // Warmup must clear only seq 0 and leave resident slots 1 & 2 intact.
        var rates = iris_rates()
        #expect(iris_session_warmup(rawSession, nil, &rates) == IRIS_OK)

        // Switching back to Fix (slot 1) and Formal (slot 2) must hit VRAM slots with bit-exact outputs.
        var fixFromSlot = ""
        let sFix = try LlamaGenerationDriver.generate(
            session: session, request: reqFix, prefixPlan: fixPlan, existingSnapshot: nil,
            residentPrefixSlot: 1, onPrefixReady: nil, onCapturedSnapshot: nil,
            onEvent: { if case .text(let s) = $0 { fixFromSlot += s } })
        #expect(sFix.prefixSlotHit)
        #expect(fixFromSlot == fixBaseline)

        var proFromSlot = ""
        let sPro = try LlamaGenerationDriver.generate(
            session: session, request: reqPro, prefixPlan: proPlan, existingSnapshot: nil,
            residentPrefixSlot: 2, onPrefixReady: nil, onCapturedSnapshot: nil,
            onEvent: { if case .text(let s) = $0 { proFromSlot += s } })
        #expect(sPro.prefixSlotHit)
        #expect(proFromSlot == proBaseline)

        // Clearing slot 1 makes subsequent loadPrefixSlot(1) fail cleanly without crashing.
        session.clearPrefixSlot(1)
        #expect(!session.loadPrefixSlot(1, nPast: fixPlan.prefixTokens.count))
    }
}
