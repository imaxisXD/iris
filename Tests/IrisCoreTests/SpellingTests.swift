import IrisSpelling
import Testing

@MainActor
@Suite struct SpellingTests {
    @Test func britishSpellingIsEnglish() {
        // Indian English spells the British way: neither the dictionary nor the language check
        // treats it as another language.
        #expect(SpellCheck.knows("colour"))
        #expect(!LanguageCheck.looksNonEnglish("please summarise the colour changes in the favourite labels"))
    }

    @Test func romanizedHindiIsAnotherLanguage() {
        #expect(LanguageCheck.looksNonEnglish("bhai order kal tak aa jayega, customer ko bol do"))
        #expect(!LanguageCheck.looksNonEnglish("hey i have checked the pr and its look fine"))
    }
}
