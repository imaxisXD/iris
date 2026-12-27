import Foundation

/// Why something failed, for the app's record of what Iris did (`gpui/src/record.rs`): one of a fixed
/// list of words, a number, and the part of a model that was missing. Never an error's own text, which
/// can hold a folder's name or a piece of somebody's message.
public struct FailureReason: Equatable, Sendable {
    /// What the app knows by name (`ModelWhy::from_code`, `CheckWhy::from_code`).
    public enum Code: String, CaseIterable, Sendable {
        // A check.
        case emptyInput, tooLong, lostNames, incomplete, emptyOutput, timedOut, offTask, moving
        // Getting the model.
        case noRoom, away, cantHold, noAccess, offline, notDownloaded, badDownload, busy, download
        case noEngine, loadFailed, engine
        /// None of the above. The number says which.
        case unknown
    }

    public var code: Code
    /// curl's, llama.cpp's or the system's number for it.
    public var number: Int?
    /// "language_model.model.embed_tokens": the app keeps it only if it looks like that.
    public var part: String?

    public init(_ code: Code, number: Int? = nil, part: String? = nil) {
        self.code = code
        self.number = number
        self.part = part
    }

    public init(_ error: Error) {
        if let known = error as? ReasonedError {
            self = known.reason
            return
        }
        let system = error as NSError
        if ModelFailure.isOffline(error) {
            self.init(.offline, number: system.userInfo[Self.curlStatus] as? Int ?? system.code)
        } else if system.domain == NSCocoaErrorDomain, system.code == CocoaError.fileWriteOutOfSpace.rawValue {
            self.init(.noRoom, number: system.code)
        } else if system.domain == NSCocoaErrorDomain, system.code == CocoaError.fileWriteNoPermission.rawValue {
            self.init(.noAccess, number: system.code)
        } else {
            self.init(.unknown, number: system.code)
        }
    }

    /// For what the reader is told: the kind is the reason. Named, so `.offline` alone always means a `Code`.
    public init(kindOf failure: ModelFailure) {
        switch failure {
        case .noRoom, .noRoomOn: self.init(.noRoom)
        case .away: self.init(.away)
        case .cantHold: self.init(.cantHold)
        case .noAccess: self.init(.noAccess)
        case .offline: self.init(.offline)
        case .notDownloaded: self.init(.notDownloaded)
        case .other: self.init(.unknown)
        }
    }

    /// Where a URLError made from curl's answer keeps curl's own number.
    public static let curlStatus = "IrisCurlStatus"

    /// What goes to the app, beside the words for the reader.
    public var fields: [String: Any] {
        var out: [String: Any] = ["why": code.rawValue]
        if let number { out["number"] = Int(Int32(clamping: number)) }
        if let part { out["part"] = part }
        return out
    }

    // MARK: - The last one a model failed for

    private static let lock = NSLock()
    nonisolated(unsafe) private static var last: (failure: ModelFailure, reason: FailureReason)?

    /// `ModelFailure` says what the reader can do and forgets the rest. Every one that's made from an
    /// error keeps the error's reason here, for the state that tells the app about it.
    public static func keep(_ error: Error, as failure: ModelFailure) {
        let reason = FailureReason(error)
        lock.withLock { last = (failure, reason) }
    }

    /// The reason kept for `failure`, or what the failure itself says.
    public static func kept(for failure: ModelFailure) -> FailureReason {
        lock.withLock { last?.failure == failure ? last?.reason : nil } ?? FailureReason(kindOf: failure)
    }
}

/// An error of Iris's own that says its reason. Each does it in a `switch` with no `default`, so a new
/// case can't be added without one.
public protocol ReasonedError: Error {
    var reason: FailureReason { get }
}

extension RewriteError: ReasonedError {
    public var reason: FailureReason {
        switch self {
        case .emptyInput: FailureReason(.emptyInput)
        case .tooLong: FailureReason(.tooLong)
        case .lostProtectedText: FailureReason(.lostNames)
        case .incomplete: FailureReason(.incomplete)
        case .emptyOutput: FailureReason(.emptyOutput)
        case .timedOut: FailureReason(.timedOut)
        case .offTask: FailureReason(.offTask)
        }
    }
}

extension ModelPlaceError: ReasonedError {
    public var reason: FailureReason {
        switch self {
        case .away: FailureReason(.away)
        case .cantHold: FailureReason(.cantHold)
        case .noAccess: FailureReason(.noAccess)
        case .noRoom: FailureReason(.noRoom)
        }
    }
}

extension CurlDownload.Failure: ReasonedError {
    public var reason: FailureReason {
        switch self {
        case .noCurl: FailureReason(.download)
        case .stopped(let status, _): FailureReason(.download, number: Int(status))
        case .wrongSize: FailureReason(.badDownload)
        case .busy: FailureReason(.busy)
        }
    }
}

extension LlamaSessionError: ReasonedError {
    public var reason: FailureReason {
        switch self {
        case .cancelled: FailureReason(.unknown)
        case .contextFull, .contextNeedsExpansion: FailureReason(.tooLong)
        case .stateError, .invalidArgument: FailureReason(.engine)
        case .decodeFailed(let status): FailureReason(.engine, number: Int(status))
        }
    }
}
