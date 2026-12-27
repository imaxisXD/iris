import Testing
@testable import IrisCore

@Suite struct MemoryPressureTests {
    @Test func whileNothingIsUnderWayItActsAtOnce() {
        var pressure = MemoryPressure()
        #expect(pressure.heard(.warning, inUse: false) == .trim)
        #expect(pressure.heard(.critical, inUse: false) == .letGo)
        #expect(pressure.heard(.normal, inUse: false) == .nothing)
        #expect(pressure.quiet() == .nothing, "already done: not a second time")
    }

    /// The Mac running out of memory while a check was under way was never acted on: the model
    /// stayed, 1.4 GB of it, for as long as nothing else happened.
    @Test func wordDuringACheckIsKeptUntilItEnds() {
        for (level, answer) in [(MemoryPressure.Level.critical, MemoryPressure.Answer.letGo), (.warning, .trim)] {
            var pressure = MemoryPressure()
            #expect(pressure.heard(level, inUse: true) == .nothing, "a check under way is never cut short")
            #expect(pressure.waiting == level)
            #expect(pressure.quiet() == answer)
            #expect(pressure.waiting == .normal)
            #expect(pressure.quiet() == .nothing, "once is enough")
        }
    }

    @Test func theLatestWordCounts() {
        var pressure = MemoryPressure()
        _ = pressure.heard(.critical, inUse: true)
        _ = pressure.heard(.normal, inUse: true)
        #expect(pressure.quiet() == .nothing, "the Mac has room again: the model stays ready")

        _ = pressure.heard(.warning, inUse: true)
        _ = pressure.heard(.critical, inUse: true)
        #expect(pressure.quiet() == .letGo)

        _ = pressure.heard(.critical, inUse: true)
        _ = pressure.heard(.warning, inUse: true)
        #expect(pressure.quiet() == .trim)
    }

    /// Word that comes in the moment between a check's end and `quiet` is acted on once.
    @Test func wordOnceItIsQuietClearsWhatWaited() {
        var pressure = MemoryPressure()
        _ = pressure.heard(.critical, inUse: true)
        #expect(pressure.heard(.normal, inUse: false) == .nothing)
        #expect(pressure.quiet() == .nothing)
    }
}
