import Foundation
#if os(Windows)
import WinSDK
#endif

/// The folder the person chose to keep the models in (another drive, say). Nil means the usual
/// one: Hugging Face's cache on the Mac, `%LOCALAPPDATA%\Iris\models` on Windows.
///
/// The app finds the folder (a drive can come back under another letter or name), makes it, and
/// hands it over ready to use. So here a chosen folder that isn't there means one thing: its
/// drive isn't connected. Nothing in the engines ever makes it, or falls back to the usual one:
/// that would quietly put gigabytes on the drive the person moved them off.
public struct ModelPlace: Equatable, Sendable {
    public let folder: URL
    /// What people call the drive: "Samsung T7", "drive D:".
    public let drive: String
    /// The biggest file the drive can hold, when its format has a limit (FAT32: 4 GB less a byte).
    public let largestFile: Int64?

    public init(folder: URL, drive: String, largestFile: Int64? = nil) {
        self.folder = folder
        self.drive = drive
        self.largestFile = largestFile
    }

    public var isThere: Bool {
        var isFolder: ObjCBool = false
        return FileManager.default.fileExists(atPath: folder.path, isDirectory: &isFolder) && isFolder.boolValue
    }

    /// Throws `ModelPlaceError.away` when the drive isn't connected.
    public func checkThere() throws {
        if !isThere { throw ModelPlaceError.away(drive: drive) }
    }

    /// Whether the drive can take a download: there, its format able to hold `largest`, and
    /// `bytes` free with `spare` left over.
    public func checkRoom(bytes: Int64, largest: Int64, spare: Int64, free: Int64?) throws {
        try checkThere()
        if let limit = largestFile, largest > limit { throw ModelPlaceError.cantHold(drive: drive) }
        let needed = max(0, bytes) + max(0, spare)
        if let free, free < needed {
            throw ModelPlaceError.noRoom(needed: needed > 0 ? needed : nil, free: max(0, free), drive: drive)
        }
    }

    /// Free space on the folder's own drive. The Mac's "important usage" figure counts what it
    /// would clear to make room, but reads 0 on drives that aren't APFS, so the larger one wins.
    public func freeBytes() -> Int64? {
        Self.freeBytes(at: folder)
    }

    public static func freeBytes(at folder: URL) -> Int64? {
        #if os(macOS)
        let values = try? folder.resourceValues(forKeys: [
            .volumeAvailableCapacityKey, .volumeAvailableCapacityForImportantUsageKey,
        ])
        let plain = values?.volumeAvailableCapacity.map(Int64.init)
        let important = values?.volumeAvailableCapacityForImportantUsage
        return [plain, important].compactMap { $0 }.max()
        #elseif os(Windows)
        let native = folder.nativeFileSystemPath
        let wide: [UInt16] = Array(native.utf16) + [0]
        var avail = ULARGE_INTEGER()
        guard GetDiskFreeSpaceExW(wide, &avail, nil, nil) else { return nil }
        return Int64(bitPattern: avail.QuadPart)
        #else
        let found = try? FileManager.default.attributesOfFileSystem(forPath: folder.path)
        return (found?[.systemFreeSize] as? NSNumber)?.int64Value
        #endif
    }

    /// Formats a byte count for people without ever producing "0.0 GB".
    public static func formatBytes(_ bytes: Int64) -> String {
        let clamped = max(0, bytes)
        if clamped >= 1_000_000_000 {
            return String(format: "%.1f GB", Double(clamped) / 1_000_000_000)
        }
        let mb = Int((Double(clamped) / 1_000_000).rounded())
        if mb >= 1 { return "\(mb) MB" }
        return clamped > 0 ? "under 1 MB" : "0 MB"
    }

    /// Normalizes a filesystem path to native separators (`C:\...` on Windows, `/...` on POSIX).
    /// Strips Foundation's leading `/C:/` quirk and trailing slashes (keeping roots `/` and `C:\`).
    public static func nativePath(from rawPath: String, isWindows: Bool = {
        #if os(Windows)
        true
        #else
        false
        #endif
    }()) -> String {
        if isWindows {
            var s = rawPath
            // Foundation on Windows sometimes returns "/C:/Users/..." from URL.path.
            if s.count >= 3, s.first == "/" {
                let chars = Array(s)
                if chars[1].isLetter && chars[2] == ":" {
                    s.removeFirst()
                }
            }
            s = s.replacingOccurrences(of: "/", with: "\\")
            while s.count > 3 && s.hasSuffix("\\") {
                s.removeLast()
            }
            return s
        } else {
            var s = rawPath
            while s.count > 1 && s.hasSuffix("/") {
                s.removeLast()
            }
            return s
        }
    }

    /// Normalizes a relative path inside a models folder to native separators.
    public static func nativeRelativePath(_ relative: String, isWindows: Bool = {
        #if os(Windows)
        true
        #else
        false
        #endif
    }()) -> String {
        isWindows ? relative.replacingOccurrences(of: "/", with: "\\") : relative
    }

    // MARK: The one in use

    private static let lock = NSLock()
    private nonisolated(unsafe) static var inUse: ModelPlace?

    /// The chosen folder, or nil for the usual one.
    public static var chosen: ModelPlace? {
        get { lock.withLock { inUse } }
        set { lock.withLock { inUse = newValue } }
    }
}

public extension URL {
    /// Native OS path (`C:\Users\...` on Windows, `/Users/...` on POSIX), never forward
    /// slashes or a leading `/C:/` on Windows.
    var nativeFileSystemPath: String {
        let raw = self.withUnsafeFileSystemRepresentation { ptr -> String in
            guard let ptr else { return self.path }
            return String(cString: ptr)
        }
        return ModelPlace.nativePath(from: raw)
    }
}

/// What's wrong with the chosen folder, said with its drive's name.
public enum ModelPlaceError: Error, Equatable, Sendable {
    /// Its drive isn't connected.
    case away(drive: String)
    /// Its drive's format can't hold a file this big.
    case cantHold(drive: String)
    /// Iris can't write there (a locked drive, or the system said no).
    case noAccess(drive: String)
    case noRoom(needed: Int64?, free: Int64?, drive: String)

    /// A file or download error on the chosen drive, in those terms: the drive went, it's full,
    /// its format can't hold a file that big, or it can't be written to. Nil when it's none of those.
    public static func reading(_ error: Error, at place: ModelPlace) -> ModelPlaceError? {
        if let known = error as? ModelPlaceError { return known }
        if !place.isThere { return .away(drive: place.drive) }

        if case CurlDownload.Failure.stopped(let status, let msg) = error, status == 23 {
            let lower = msg.lowercased()
            if lower.contains("file too large") || lower.contains("too large") {
                return .cantHold(drive: place.drive)
            }
            if lower.contains("permission denied") || lower.contains("read-only") || lower.contains("access is denied") {
                return .noAccess(drive: place.drive)
            }
            if lower.contains("no space") || lower.contains("disk full") || lower.contains("not enough space") {
                return .noRoom(needed: nil, free: place.freeBytes(), drive: place.drive)
            }
            if !FileManager.default.isWritableFile(atPath: place.folder.path) {
                return .noAccess(drive: place.drive)
            }
            return .noRoom(needed: nil, free: place.freeBytes(), drive: place.drive)
        }

        var current: NSError? = error as NSError
        while let ns = current {
            if ns.domain == NSCocoaErrorDomain {
                switch ns.code {
                case CocoaError.Code.fileWriteNoPermission.rawValue, CocoaError.Code.fileWriteVolumeReadOnly.rawValue,
                     CocoaError.Code.fileReadNoPermission.rawValue:
                    return .noAccess(drive: place.drive)
                case CocoaError.Code.fileWriteOutOfSpace.rawValue:
                    return .noRoom(needed: nil, free: place.freeBytes(), drive: place.drive)
                default: break
                }
            }
            if ns.domain == NSPOSIXErrorDomain {
                switch ns.code {
                case 1, 13, 30: // EPERM, EACCES, EROFS
                    return .noAccess(drive: place.drive)
                case 27: // EFBIG
                    return .cantHold(drive: place.drive)
                case 28, 69, 122: // ENOSPC, macOS EDQUOT, Linux EDQUOT
                    return .noRoom(needed: nil, free: place.freeBytes(), drive: place.drive)
                case 19: // ENODEV
                    return .away(drive: place.drive)
                default: break
                }
            }
            current = ns.userInfo[NSUnderlyingErrorKey] as? NSError
        }
        return nil
    }
}

extension ModelFailure {
    public init(_ error: ModelPlaceError) {
        switch error {
        case .away(let drive): self = .away(drive: drive)
        case .cantHold(let drive): self = .cantHold(drive: drive)
        case .noAccess(let drive): self = .noAccess(drive: drive)
        case .noRoom(let needed, let free, let drive):
            self = .noRoomOn(
                drive: drive,
                needed: needed.map(ModelPlace.formatBytes),
                free: free.map(ModelPlace.formatBytes)
            )
        }
    }
}
