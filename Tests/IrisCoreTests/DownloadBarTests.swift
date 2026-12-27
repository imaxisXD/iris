import Testing
@testable import IrisCore

struct DownloadBarTests {
    @Test func itOnlyGoesForward() {
        var bar = DownloadBar(share: 0.3)
        #expect([0.2, 0.3, 0.5, 0.4].map { bar.hears($0, round: 0) } == [false, true, true, false])
    }

    /// The file came wrong: back to nothing, whatever arrives late from before.
    @Test func aFileThatComesAgainPutsItBackOnce() {
        var bar = DownloadBar()
        let news = [(0.99, 0), (0, 1), (0.998, 0), (0.01, 1), (0.02, 1)]
        #expect(news.map { bar.hears($0, round: $1) } == [true, true, false, true, true])
    }

    /// The new round's first bytes can be heard of before its start is.
    @Test func newsOfTheNewRoundCanComeFirst() {
        var bar = DownloadBar()
        let news = [(0.99, 0), (0.1, 1), (0, 1), (0.2, 1)]
        #expect(news.map { bar.hears($0, round: $1) } == [true, true, false, true])
    }

    @Test func roundsAreCounted() {
        let rounds = DownloadRounds()
        #expect([rounds.now, rounds.next(), rounds.now] == [0, 1, 1])
    }
}
