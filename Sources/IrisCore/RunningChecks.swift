import Foundation

/// The check the helper is doing now, and the one rule for how checks end: **whoever takes a check
/// off here says how it ended**, so every check the app sent has exactly one ending.
///
/// - The check itself, with its answer or what went wrong (`end`).
/// - Whoever stopped it for a newer one or refused it (`start`), or stopped it for good (`stop`):
///   both hand back the check whose asker still waits and has to be told.
/// - Nobody, when the app cancelled it (`cancel`): then the app isn't waiting.
public final class RunningChecks: @unchecked Sendable {
    /// One check, told apart from an earlier one with the same number.
    public struct Check: Equatable, Sendable {
        public let id: Int
        fileprivate let turn: Int
    }

    private struct Running {
        let check: Check
        /// A tone read ahead: nobody has asked to see it, so it gives way to every other check.
        let readAhead: Bool
        let task: Task<Void, Never>
    }

    private let lock = NSLock()
    /// Never more than one: a check stops whatever was running.
    private var running: Running?
    private var turns = 0

    public init() {}

    /// Starts check `id` with the task `work` makes, and stops the one that was running. Returns the
    /// check given up for it, to be told so: the one that was running; or `id` itself, never started,
    /// when it only reads ahead and somebody waits for the one running.
    public func start(id: Int, readAhead: Bool, _ work: (Check) -> Task<Void, Never>) -> Int? {
        let (refused, old): (Bool, Running?) = lock.withLock {
            if readAhead, let running, !running.readAhead { return (true, nil) }
            let old = running
            turns += 1
            let check = Check(id: id, turn: turns)
            // Made under the lock: a check that's over at once waits here to take itself off, so it
            // can't be off before it's on, and then look as if it ran for ever.
            running = Running(check: check, readAhead: readAhead, task: work(check))
            return (false, old)
        }
        if refused { return id }
        old?.task.cancel()
        return old?.check.id
    }

    /// `check` is over: true when it says so itself, false when it was taken off before.
    public func end(_ check: Check) -> Bool {
        lock.withLock {
            guard running?.check == check else { return false }
            running = nil
            return true
        }
    }

    /// The app cancelled check `id`, so nobody is told.
    public func cancel(id: Int) {
        let task: Task<Void, Never>? = lock.withLock {
            guard running?.check.id == id else { return nil }
            defer { running = nil }
            return running?.task
        }
        task?.cancel()
    }

    /// Stops the check running, if any: its number, to be told, and its task, to wait for.
    public func stop() -> (id: Int, task: Task<Void, Never>)? {
        let old: Running? = lock.withLock {
            defer { running = nil }
            return running
        }
        old?.task.cancel()
        return old.map { ($0.check.id, $0.task) }
    }
}
