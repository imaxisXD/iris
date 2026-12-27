import Foundation
import Testing
@testable import IrisCore

/// What the app's record is told about a failure: a word from a fixed list, a number, never the text.
@Suite struct FailureReasonTests {
    private let secret = "/Users/priya/Desktop/Divorce letter.txt"

    @Test func everyErrorOfIrissOwnHasItsReason() {
        #expect(FailureReason(RewriteError.lostProtectedText) == FailureReason(.lostNames))
        #expect(FailureReason(RewriteError.incomplete) == FailureReason(.incomplete))
        #expect(FailureReason(ModelPlaceError.noAccess(drive: secret)) == FailureReason(.noAccess))
        #expect(FailureReason(CurlDownload.Failure.stopped(60, secret)) == FailureReason(.download, number: 60))
        #expect(FailureReason(LlamaSessionError.decodeFailed(-6)) == FailureReason(.engine, number: -6))
    }

    @Test func noConnectionKeepsCurlsNumber() {
        let error = URLError(.notConnectedToInternet, userInfo: [FailureReason.curlStatus: 35])
        #expect(ModelFailure.isOffline(error))
        #expect(FailureReason(error) == FailureReason(.offline, number: 35))
        #expect(FailureReason(URLError(.timedOut)) == FailureReason(.offline, number: URLError.timedOut.rawValue))
    }

    @Test func nothingAnErrorSaysGetsOut() throws {
        let errors: [Error] = [
            NSError(domain: secret, code: 9, userInfo: [NSLocalizedDescriptionKey: secret, NSFilePathErrorKey: secret]),
            CocoaError(.fileReadNoSuchFile, userInfo: [NSFilePathErrorKey: secret]),
            CurlDownload.Failure.stopped(23, secret),
            LlamaSessionError.invalidArgument(secret),
            ModelPlaceError.away(drive: secret),
        ]
        for error in errors {
            let sent = try JSONSerialization.data(withJSONObject: FailureReason(error).fields)
            #expect(!String(decoding: sent, as: UTF8.self).contains("riya"), "\(error)")
        }
    }

    @Test func aFailuresReasonIsTheErrorItWasMadeFrom() {
        FailureReason.keep(CurlDownload.Failure.stopped(22, ""), as: .other)
        #expect(FailureReason.kept(for: .other) == FailureReason(.download, number: 22))
        #expect(FailureReason.kept(for: .notDownloaded) == FailureReason(.notDownloaded), "another failure's own")
    }
}
