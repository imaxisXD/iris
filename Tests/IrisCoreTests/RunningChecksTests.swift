import Foundation
import Testing
@testable import IrisCore

/// Every check the app sends ends in exactly one answer, unless the app cancels it. When a newer
/// check stopped an older one in silence, whoever asked waited for ever: Quick Fix, then the panel
/// a moment later, and Quick Fix did nothing more until Iris was opened again.
struct RunningChecksTests {
    /// A check whose work never ends by itself, so nothing here depends on how fast anything runs.
    private final class Asked {
        let checks = RunningChecks()
        var on: [Int: RunningChecks.Check] = [:]
        private(set) var made: [Int: Task<Void, Never>] = [:]

        func ask(_ id: Int, readAhead: Bool = false) -> Int? {
            checks.start(id: id, readAhead: readAhead) { check in
                on[id] = check
                let task = Task<Void, Never> { while !Task.isCancelled { await Task.yield() } }
                made[id] = task
                return task
            }
        }
    }

    @Test func aNewerCheckSaysWhichOneItStopped() {
        let a = Asked()
        #expect(a.ask(1) == nil)
        #expect(a.ask(2) == 1, "Quick Fix (1) is told when the panel (2) takes its place")
        #expect(a.made[1]!.isCancelled && !a.made[2]!.isCancelled)
        #expect(!a.checks.end(a.on[1]!), "it was told already: it doesn't end a second time")
        #expect(a.checks.end(a.on[2]!))
        #expect(!a.checks.end(a.on[2]!))
    }

    @Test func aReadAheadIsToldWhenItIsRefusedOrStopped() {
        let a = Asked()
        #expect(a.ask(1) == nil)
        #expect(a.ask(2, readAhead: true) == 2, "somebody waits for 1")
        #expect(a.made[2] == nil, "a refused one never starts")
        #expect(!a.made[1]!.isCancelled)
        #expect(a.checks.end(a.on[1]!))
        #expect(a.ask(3, readAhead: true) == nil)
        #expect(a.ask(4, readAhead: true) == 3)
        #expect(a.ask(5) == 4)
        #expect(a.checks.end(a.on[5]!))
    }

    @Test func nobodyIsToldAboutACheckTheAppCancelled() {
        let a = Asked()
        _ = a.ask(1)
        a.checks.cancel(id: 7)
        #expect(!a.made[1]!.isCancelled, "another number's")
        a.checks.cancel(id: 1)
        #expect(a.made[1]!.isCancelled)
        #expect(!a.checks.end(a.on[1]!))
        #expect(a.ask(2) == nil)
        #expect(a.checks.stop()?.id == 2, "stopped for good, it's still told")
        #expect(a.made[2]!.isCancelled)
        #expect(a.checks.stop() == nil)
    }

    /// A link on its own is answered at once, without the model. A check that's over before it's on
    /// the list must not stay on it: every read-ahead after it was refused.
    @Test func aCheckOverAtOnceLeavesNothingRunning() async {
        let checks = RunningChecks()
        for n in 0..<2_000 {
            var task: Task<Void, Never>?
            _ = checks.start(id: n, readAhead: false) { check in
                let t = Task<Void, Never> { _ = checks.end(check) }
                task = t
                return t
            }
            await task!.value
            #expect(checks.stop() == nil)
        }
    }

    /// Any order of asking, reading ahead, cancelling, stopping and finishing: one ending each, and
    /// none for a check the app cancelled.
    @Test func inAnyOrderEveryCheckEndsOnce() {
        var seed: UInt64 = 26_12_2026
        func roll(_ n: Int) -> Int {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((seed >> 33) % UInt64(n))
        }
        for _ in 0..<300 {
            let a = Asked()
            var endings: [Int: Int] = [:]
            var cancelled: Set<Int> = []
            var last = 0
            for _ in 0..<40 {
                switch roll(8) {
                case 0...2: last += 1; if let id = a.ask(last) { endings[id, default: 0] += 1 }
                case 3...4: last += 1; if let id = a.ask(last, readAhead: true) { endings[id, default: 0] += 1 }
                case 5 where last > 0:
                    let id = last - roll(min(last, 3))
                    a.checks.cancel(id: id)
                    if endings[id] == nil { cancelled.insert(id) }
                case 6: if let id = a.checks.stop()?.id { endings[id, default: 0] += 1 }
                default:  // Any of them finishes, the stopped ones too, as a check winding down does.
                    let started = a.on.keys.sorted()
                    guard !started.isEmpty else { continue }
                    let id = started[roll(started.count)]
                    if a.checks.end(a.on[id]!) { endings[id, default: 0] += 1 }
                }
            }
            for (id, check) in a.on where a.checks.end(check) { endings[id, default: 0] += 1 }
            for id in 1...max(last, 1) where id <= last {
                #expect(endings[id, default: 0] == (cancelled.contains(id) ? 0 : 1), "check \(id)")
            }
            a.made.values.forEach { $0.cancel() }
        }
    }
}
