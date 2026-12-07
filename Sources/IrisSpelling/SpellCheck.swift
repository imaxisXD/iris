import AppKit

/// Dictionary membership check for `LanguageCheck.looksNonEnglish`.
@MainActor
public enum SpellCheck {
    /// Whether either English dictionary knows the word. Indian English spells the British
    /// way ("colour", "summarise"), so either will do.
    public static func knows(_ word: String) -> Bool {
        [american, british].contains { language in
            NSSpellChecker.shared.checkSpelling(of: word, startingAt: 0, language: language, wrap: false,
                                                inSpellDocumentWithTag: 0, wordCount: nil).location == NSNotFound
        }
    }

    private static let american = "en"
    private static let british = "en_GB"
}
