import Foundation

/// A small file trained to go with one model: thin matrices the engine adds to the model's own while
/// it fixes mistakes. The model's file stays as it is, so everything else (the tones) reads it alone.
///
/// Two things always change together: the matrices, and how hard Fix is pushed away from "nothing to
/// fix" (`EditFixConfig.deltaSingle`, `deltaMulti`). A trained model finds more by itself, so the
/// plain model's push would have it touch text that was right. So the push is chosen by what the engine
/// has really loaded, never by what is on the disk, and it travels with the add-on: `EditFixConfig`
/// holds both, and every request made from it says which add-on it's for, if any (`DecodeHints.addon`):
/// Fast's push would be as wrong on Tiny's as on the model without one.
public struct FixAddon: Equatable, Sendable {
    /// The model it was trained with (`ModelCatalog`'s id).
    public let model: String
    /// The push it was tested with, on a draft of one part and of several.
    public let deltaSingle: Float
    public let deltaMulti: Float
    /// Whether it also helps when Fix translates another language into English.
    public let translates: Bool

    public init(model: String, deltaSingle: Float, deltaMulti: Float, translates: Bool) {
        self.model = model
        self.deltaSingle = deltaSingle
        self.deltaMulti = deltaMulti
        self.translates = translates
    }

    public static let fast = FixAddon(model: ModelCatalog.fast.id, deltaSingle: 2, deltaMulti: 1, translates: true)
    /// Tiny's made its translations worse, so they go on without it.
    public static let tiny = FixAddon(model: ModelCatalog.tiny.id, deltaSingle: 3, deltaMulti: 1.5, translates: false)

    /// The one made for this model (`ModelCatalog`'s ids), if any.
    public static func made(for id: String) -> FixAddon? {
        [fast, tiny].first { $0.model == id }
    }

    /// Whether a request of this kind is answered with it. Never a tone.
    public func isOn(for kind: GenerationModeKind) -> Bool {
        switch kind {
        case .fix, .editFix: true
        case .translate: translates
        case .tone: false
        }
    }

    /// Ends the name of a prompt's fixed part (`Rewriter.cacheKey`) when it's read with the add-on. What
    /// a model remembers of a prompt is only good for the weights that read it, and a wrong one gives
    /// no error, just another answer: so the same prompt read with and without never shares a name.
    /// Its front stays as it was (`GenerationModeKind.inferred(fromCacheKey:)` reads it).
    var mark: String { "+addon-\(model)" }

    /// The add-on a prompt of this name is read with, if any.
    public static func named(in cacheKey: String?) -> FixAddon? {
        [fast, tiny].first { cacheKey?.hasSuffix($0.mark) ?? false }
    }
}

extension EditFixConfig {
    /// The same tokens with the push `addon` was tested with.
    public func with(_ addon: FixAddon) -> EditFixConfig {
        EditFixConfig(
            checkTokenId: checkTokenId, sectionTokenId: sectionTokenId,
            checkAliasTokenIds: checkAliasTokenIds, sectionAliasTokenIds: sectionAliasTokenIds,
            deltaSingle: addon.deltaSingle, deltaMulti: addon.deltaMulti, addon: addon)
    }
}

extension FixProtocol {
    /// How Fix talks to the model that is loaded: with the add-on's push only when `loaded` is the
    /// add-on the engine has in memory with it.
    public func with(loaded addon: FixAddon?) -> FixProtocol {
        guard let addon, case .hybridEdit(let config) = self else { return self }
        return .hybridEdit(config.with(addon))
    }

    /// The add-on a Fix of this kind is answered with, if any.
    public func addon(for kind: GenerationModeKind) -> FixAddon? {
        editConfig?.addon.flatMap { $0.isOn(for: kind) ? $0 : nil }
    }
}
