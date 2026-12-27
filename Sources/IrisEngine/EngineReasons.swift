import Foundation
import IrisCore
import MLXLLM
import MLXLMCommon
import MLXNN

// Why this engine's errors happened, for the app's record (`FailureReason`).

extension EngineError: ReasonedError {
    public var reason: FailureReason {
        switch self {
        case .notEnoughDisk: FailureReason(.noRoom)
        case .notDownloaded: FailureReason(.notDownloaded)
        }
    }
}

extension UsualDownload.Refused: ReasonedError {
    var reason: FailureReason { FailureReason(.download) }
}

extension AddonMismatch: ReasonedError {
    public var reason: FailureReason { FailureReason(.loadFailed) }
}

/// The model's files and its code don't fit together: which part, never the file it was read from.
extension UpdateError: ReasonedError {
    public var reason: FailureReason {
        let named: [String]
        switch self {
        case .unableToCollectModulesFromContainer(let path, _), .mismatchedSize(let path, _, _, _),
             .keyNotFound(let path, _), .settingArrayWithModule(let path, _), .incompatibleItems(let path, _, _, _):
            named = path
        case .unhandledKeys(let path, _, let keys): named = path + keys.sorted().prefix(1)
        case .mismatchedContainers(let base, let key): named = [base, key]
        case .needModuleInfo, .unableToSet, .unableToCast, .unexpectedStructure: named = []
        }
        return FailureReason(.loadFailed, part: named.isEmpty ? nil : named.joined(separator: "."))
    }
}
