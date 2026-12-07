// The one thread llama.cpp runs on. Every model and session call in the shim is worker-confined
// (iris_llama.h, THREADING), and a decode can take seconds on a CPU, so none of it may run on
// Swift's cooperative pool: callers suspend on a continuation (or read a stream) while a
// dedicated OS thread does the work, one job at a time.

import CIrisLlama
import Foundation

// MARK: - Cancel tokens

/// A shim cancel token (`iris_cancel`): any thread may fire it, and a shim call polling it returns
/// `IRIS_CANCELLED` within one graph node of compute. Freed when the last reference goes, which is
/// after the job that hands it to the shim has returned.
final class CancelToken: @unchecked Sendable {
    let raw: OpaquePointer

    init() {
        // NULL only when out of memory, where nothing else would work either.
        guard let raw = iris_cancel_new() else { fatalError("iris_cancel_new: out of memory") }
        self.raw = raw
    }

    deinit { iris_cancel_free(raw) }

    /// Idempotent, lock-free, never blocks.
    func fire() { iris_cancel_fire(raw) }

    var isFired: Bool { iris_cancel_fired(raw) }
}

// MARK: - The worker

/// A dedicated OS thread that owns `State` and runs jobs on it one at a time.
///
/// - **Urgent** jobs (a check, loading the model) run before any queued background job, and
///   submitting one fires the cancel token of a background job already running (a prewarm or the
///   warm-up), which then stops within one graph node.
/// - **Background** jobs run when no urgent job is waiting.
/// - Cancelling the Swift task (or ending the stream) fires the job's token: a queued job is
///   dropped at once with `CancellationError`; a running one stops at its next poll.
/// - `shutdown()` runs the shutdown hook (which aborts an in-flight decode), fires every token,
///   lets the running job return, then runs `teardown` on this thread and ends it. Nothing is freed
///   while a job can still touch it. Submissions after it throw `CancellationError`.
///
/// The thread keeps the worker alive until `shutdown()`: call it exactly when done.
final class InferenceWorker<State>: @unchecked Sendable {
    enum Priority: Sendable { case urgent, background }

    /// One unit of work. `execute` runs on the worker thread; `skip` is called instead (exactly
    /// once, never under the lock) when the job is dropped before it starts.
    final class Job {
        let priority: Priority
        let token = CancelToken()
        fileprivate let execute: (inout State, CancelToken) -> Void
        fileprivate let skip: (Error) -> Void

        fileprivate init(
            priority: Priority, execute: @escaping (inout State, CancelToken) -> Void, skip: @escaping (Error) -> Void
        ) {
            self.priority = priority
            self.execute = execute
            self.skip = skip
        }
    }

    private let condition = NSCondition()
    // Everything below is guarded by `condition`, except `state` (worker thread only).
    private var urgent: [Job] = []
    private var background: [Job] = []
    private var running: Job?
    private var closing = false
    private var teardownPending = false
    private var exited = false
    private var shutdownWaiters: [CheckedContinuation<Void, Never>] = []
    /// Urgent jobs queued or running.
    private var urgentInFlight = 0
    private var lastUrgentEnd: TimeInterval = 0

    /// The worker's state, in an object of its own: touched only on the worker thread, and never
    /// at the same address as the fields other threads read (a zero-sized `State` laid out inline
    /// would share one).
    private let box: StateBox
    private let teardown: (inout State) -> Void
    private let shutdownHook: (@Sendable () -> Void)?

    /// - Parameters:
    ///   - onShutdown: called once, first thing in `shutdown()`, from the caller's thread. Must be
    ///     lock-free and safe whatever the worker is doing (`iris_session_request_shutdown`).
    ///   - teardown: runs on the worker thread after the last job, then the thread ends.
    init(
        name: String, state: State, qos: QualityOfService = .userInitiated, stackSize: Int = 8 * 1024 * 1024,
        onShutdown: (@Sendable () -> Void)? = nil, teardown: @escaping (inout State) -> Void = { _ in }
    ) {
        box = StateBox(state)
        self.teardown = teardown
        self.shutdownHook = onShutdown
        // The thread holds the worker until `loop` returns after teardown.
        let thread = Thread { [self] in self.loop() }
        thread.name = name
        thread.stackSize = stackSize
        thread.qualityOfService = qos
        thread.start()
    }

    // MARK: Submitting

    /// Runs `body` on the worker thread and returns its result. Cancelling the calling task fires
    /// the job's token (and drops it if it hasn't started).
    func run<T: Sendable>(
        priority: Priority = .urgent, _ body: @escaping @Sendable (inout State, CancelToken) throws -> T
    ) async throws -> T {
        let box = ResultBox<T>()
        let job = Job(
            priority: priority,
            execute: { state, token in box.resolve(Result { try body(&state, token) }) },
            skip: { box.resolve(.failure($0)) })
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                box.attach(continuation)
                if !self.enqueue(job) { job.skip(CancellationError()) }
            }
        } onCancel: {
            self.cancel(job)
        }
    }

    /// Streams what `body` yields from the worker thread. Ending the stream early (the consumer
    /// stops, or its task is cancelled) fires the job's token.
    func stream<Element: Sendable>(
        priority: Priority = .urgent,
        _ body: @escaping @Sendable (inout State, CancelToken, (Element) -> Void) throws -> Void
    ) -> AsyncThrowingStream<Element, Error> {
        AsyncThrowingStream { continuation in
            let job = Job(
                priority: priority,
                execute: { state, token in
                    do {
                        try body(&state, token) { continuation.yield($0) }
                        continuation.finish()
                    } catch {
                        continuation.finish(throwing: error)
                    }
                },
                skip: { continuation.finish(throwing: $0) })
            continuation.onTermination = { [weak self] _ in self?.cancel(job) }
            if !self.enqueue(job) { job.skip(CancellationError()) }
        }
    }

    /// False when the worker is closing or the job was cancelled before it got here: the caller
    /// skips it (outside the lock, since `skip` may run a stream's `onTermination`).
    private func enqueue(_ job: Job) -> Bool {
        condition.lock()
        defer { condition.unlock() }
        guard !closing, !job.token.isFired else { return false }
        switch job.priority {
        case .urgent:
            urgent.append(job)
            urgentInFlight += 1
            // A prewarm or warm-up in progress gives way now, not after its last chunk.
            if let running, running.priority == .background { running.token.fire() }
        case .background:
            background.append(job)
        }
        condition.signal()
        return true
    }

    /// Fires the job's token, and drops it with `CancellationError` if it is still queued.
    func cancel(_ job: Job) {
        job.token.fire()
        condition.lock()
        var dropped = false
        if let index = urgent.firstIndex(where: { $0 === job }) {
            urgent.remove(at: index)
            urgentInFlight -= 1
            lastUrgentEnd = Self.now
            dropped = true
        } else if let index = background.firstIndex(where: { $0 === job }) {
            background.remove(at: index)
            dropped = true
        }
        condition.unlock()
        if dropped { job.skip(CancellationError()) }
    }

    // MARK: State

    /// No urgent job queued or running, and none ended in the last `seconds`.
    func isQuiet(idleFor seconds: TimeInterval) -> Bool {
        condition.lock()
        defer { condition.unlock() }
        return urgentInFlight == 0 && Self.now - lastUrgentEnd >= seconds
    }

    /// Jobs waiting (not the running one).
    var queuedJobs: Int {
        condition.lock()
        defer { condition.unlock() }
        return urgent.count + background.count
    }

    /// `shutdown()` has started: nothing new will run.
    var isClosing: Bool {
        condition.lock()
        defer { condition.unlock() }
        return closing
    }

    // MARK: Shutdown

    /// Stops everything and frees the state on the worker thread; returns once the thread is done.
    /// Safe to call more than once and from several tasks: every caller waits for the same end.
    func shutdown() async {
        await withCheckedContinuation { (waiter: CheckedContinuation<Void, Never>) in
            condition.lock()
            if exited {
                condition.unlock()
                waiter.resume()
                return
            }
            shutdownWaiters.append(waiter)
            if closing {
                condition.unlock()
                return
            }
            closing = true
            // Before teardown can possibly start: the hook may touch what teardown frees.
            shutdownHook?()
            let dropped = urgent + background
            urgentInFlight -= urgent.count
            urgent.removeAll()
            background.removeAll()
            running?.token.fire()
            for job in dropped { job.token.fire() }
            teardownPending = true
            condition.signal()
            condition.unlock()
            for job in dropped { job.skip(CancellationError()) }
        }
    }

    // MARK: The thread

    private func loop() {
        while true {
            condition.lock()
            while urgent.isEmpty && background.isEmpty && !teardownPending {
                condition.wait()
            }
            let job: Job? = !urgent.isEmpty ? urgent.removeFirst() : !background.isEmpty ? background.removeFirst() : nil
            guard let job else {
                // The free job: the queues are empty and stay empty (`closing` refuses new work).
                condition.unlock()
                teardown(&box.state)
                condition.lock()
                exited = true
                let waiters = shutdownWaiters
                shutdownWaiters.removeAll()
                condition.unlock()
                for waiter in waiters { waiter.resume() }
                return
            }
            running = job
            condition.unlock()

            if job.token.isFired {
                job.skip(CancellationError())
            } else {
                job.execute(&box.state, job.token)
            }

            condition.lock()
            running = nil
            if job.priority == .urgent {
                urgentInFlight -= 1
                lastUrgentEnd = Self.now
            }
            condition.unlock()
        }
    }

    private static var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    private final class StateBox {
        var state: State
        init(_ state: State) { self.state = state }
    }
}

/// Hands a job's result to its continuation exactly once, whichever arrives first.
private final class ResultBox<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<T, Error>?
    private var result: Result<T, Error>?
    private var done = false

    func attach(_ continuation: CheckedContinuation<T, Error>) {
        lock.lock()
        if let result {
            done = true
            self.result = nil
            lock.unlock()
            continuation.resume(with: result)
            return
        }
        self.continuation = continuation
        lock.unlock()
    }

    func resolve(_ result: Result<T, Error>) {
        lock.lock()
        guard !done else {
            lock.unlock()
            return
        }
        guard let continuation else {
            // Resolved before the continuation is attached: the first result wins.
            if self.result == nil { self.result = result }
            lock.unlock()
            return
        }
        done = true
        self.continuation = nil
        lock.unlock()
        continuation.resume(with: result)
    }
}
