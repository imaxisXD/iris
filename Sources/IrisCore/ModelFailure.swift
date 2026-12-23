import Foundation

/// Why getting the model failed, in the reader's terms, so each screen can say what to do.
/// The engine reports it in its state (`EngineState.failed`) and maps its own errors to it.
public enum ModelFailure: Equatable, Sendable {
    /// Not enough disk space: the figures are already formatted ("6.2 GB").
    case noRoom(needed: String, free: String)
    /// The same, on the drive the person chose for the models. Either figure may be absent
    /// when a write ran out of space before the total was known (never shown as "0.0 GB").
    case noRoomOn(drive: String, needed: String?, free: String?)
    /// The drive the person chose for the models isn't connected.
    case away(drive: String)
    /// That drive's format can't hold a file as big as this model's.
    case cantHold(drive: String)
    /// Iris can't write to that drive.
    case noAccess(drive: String)
    /// No internet. The download resumes where it stopped once there is.
    case offline
    /// The model isn't on this Mac and nothing asked to download it.
    case notDownloaded
    /// Anything else. The system's own words go to the log, never on screen.
    case other

    /// Another attempt can work: being offline passes, and an unknown failure may. A full
    /// disk doesn't (the page retries by itself once there's room), and a missing model
    /// needs setup, not a retry.
    public var canRetry: Bool {
        switch self {
        case .offline, .other: true
        case .noRoom, .noRoomOn, .away, .cantHold, .noAccess, .notDownloaded: false
        }
    }

    /// What's wrong with the drive the person chose, one sentence for every screen; nil for
    /// anything that isn't about it. Never mentions "in Settings" (each screen adds its own button).
    private var aboutTheDrive: String? {
        switch self {
        case .noRoomOn(let drive, let needed, let free):
            if let needed, let free {
                return "The model needs \(needed) free, and \(drive) has \(free). Free up some space, or choose another place."
            }
            if let free {
                return "There isn't enough room on \(drive) (\(free) free). Free up some space, or choose another place."
            }
            if let needed {
                return "The model needs \(needed) free on \(drive). Free up some space, or choose another place."
            }
            return "\(drive.prefix(1).uppercased() + drive.dropFirst()) ran out of space. Free up some space, or choose another place."
        case .away(let drive):
            return "Iris keeps its model on \(drive), which isn't connected. Connect it and Iris carries on."
        case .cantHold(let drive):
            return "\(drive.prefix(1).uppercased() + drive.dropFirst()) can't hold a file as big as this model. Choose another place."
        case .noAccess(let drive):
            return "Iris isn't allowed to save to \(drive). Choose another place."
        case .noRoom, .offline, .notDownloaded, .other:
            return nil
        }
    }

    /// The whole story in one plain sentence, standing alone: the slip and Settings.
    public var sentence: String {
        if let aboutTheDrive { return aboutTheDrive }
        #if os(Windows)
        switch self {
        case .noRoom(let needed, let free): return "The model needs \(needed) free, and this PC has \(free). Free up some space."
        case .offline: return "No internet. The model downloads once, and picks up where it stopped."
        case .notDownloaded: return "The model isn't on this PC yet. Click the Iris icon by the clock and finish setup to download it."
        default: return "Couldn't get the model ready. Try again in a moment."
        }
        #else
        switch self {
        case .noRoom(let needed, let free): return "The model needs \(needed) free, and this Mac has \(free). Free up some space."
        case .offline: return "No internet. The model downloads once, and picks up where it stopped."
        case .notDownloaded: return "The model isn't on this Mac yet. Open the menu bar flower and finish setup to download it."
        default: return "Couldn't get the model ready. Try again in a moment."
        }
        #endif
    }

    /// What to do, after a lead that already says what happened ("no internet"): the message
    /// by your text, the panel's VoiceOver line and setup.
    public var nextStep: String {
        if let aboutTheDrive { return aboutTheDrive }
        #if os(Windows)
        switch self {
        case .noRoom(let needed, let free): return "The model needs \(needed) free, and this PC has \(free). Free up some space."
        case .offline: return "The model downloads once and needs the internet for that. It picks up where it stopped."
        case .notDownloaded: return "Click the Iris icon by the clock and finish setup to download it."
        default: return "Something got in the way. Try again in a moment; it picks up where it stopped."
        }
        #else
        switch self {
        case .noRoom(let needed, let free): return "The model needs \(needed) free, and this Mac has \(free). Free up some space."
        case .offline: return "The model downloads once and needs the internet for that. It picks up where it stopped."
        case .notDownloaded: return "Open the menu bar flower and finish setup to download it."
        default: return "Something got in the way. Try again in a moment; it picks up where it stopped."
        }
        #endif
    }

    /// True for the network errors that mean "no connection right now".
    public static func isOffline(_ error: Error) -> Bool {
        let codes: Set<Int> = [
            NSURLErrorNotConnectedToInternet, NSURLErrorNetworkConnectionLost, NSURLErrorTimedOut,
            NSURLErrorCannotFindHost, NSURLErrorCannotConnectToHost, NSURLErrorDNSLookupFailed,
            NSURLErrorInternationalRoamingOff, NSURLErrorDataNotAllowed,
        ]
        var current: NSError? = error as NSError
        while let ns = current {
            if ns.domain == NSURLErrorDomain, codes.contains(ns.code) { return true }
            current = ns.userInfo[NSUnderlyingErrorKey] as? NSError
        }
        return false
    }
}
