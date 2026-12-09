import Foundation
import NaturalLanguage

/// Is this draft mostly not English? Then Fix translates instead of correcting (the app passes
/// this to `Rewriter`), and the panel says so rather than showing a diff across two languages.
///
/// Two signals, because neither is enough alone:
/// - a non-Latin script (Devanagari, Arabic…), which the language recognizer reads well;
/// - romanized Hindi ("kal tak aa jayega"), which it reads only as "not English". Paired
///   with the share of words the English dictionaries don't know, that's reliable, while a
///   typo-ridden English draft still scores as English.
import Foundation
import NaturalLanguage

/// Is this draft mostly not English? Then Fix translates instead of correcting (the app passes
/// this to `Rewriter`), and the panel says so rather than showing a diff across two languages.
///
/// Two signals, because neither is enough alone:
/// - a non-Latin script (Devanagari, Arabic…), which the language recognizer reads well;
/// - romanized Hindi ("kal tak aa jayega"), which it reads only as "not English". Paired
///   with the share of words the English dictionaries don't know, that's reliable, while a
///   typo-ridden English draft still scores as English.
public enum LanguageCheck {
    private static let recognizerLock = NSLock()
    private nonisolated(unsafe) static let sharedRecognizer = NLLanguageRecognizer()
    private static let maxRecognizerChars = 2048
    private static let maxUniqueDictionaryProbes = 48

    public static func looksNonEnglish(_ text: String) -> Bool {
        // Single-pass Unicode scalar count (zero intermediate scalar arrays) with ASCII fast path.
        var letterCount = 0
        var nonBaseCount = 0
        var nonLatinScriptCount = 0
        var latinCount = 0

        for scalar in text.unicodeScalars {
            let v = scalar.value
            if v < 0x80 {
                if (v >= 0x41 && v <= 0x5A) || (v >= 0x61 && v <= 0x7A) {
                    letterCount += 1
                    latinCount += 1
                }
            } else if CharacterSet.letters.contains(scalar) {
                letterCount += 1
                if v < 0x250 {
                    latinCount += 1
                } else {
                    nonLatinScriptCount += 1
                }
            } else if CharacterSet.nonBaseCharacters.contains(scalar) {
                nonBaseCount += 1
                if v >= 0x250 {
                    nonLatinScriptCount += 1
                }
            }
        }

        // Include combining marks (e.g. Devanagari anusvara/matras) when counting non-Latin scripts
        // so short phrases like "कल मिलें" aren't dropped by the letter threshold.
        let totalScript = letterCount + nonBaseCount
        if totalScript >= 6, Double(nonLatinScriptCount) / Double(totalScript) > 0.4 { return true }
        guard letterCount >= 8 else { return false }
        if Double(latinCount) / Double(letterCount) < 0.6 { return true }

        let allTokens = text.split(whereSeparator: { !$0.isLetter && $0 != "'" }).filter { $0.count > 1 }
        let allUppercase = allTokens.count >= 4 && allTokens.allSatisfy { w in w.allSatisfy { !$0.isLowercase } }
        // Lowercase words only unless the whole message is ALL-CAPS (a single capitalized word is as likely a name).
        var uniqueOrder: [String] = []
        var countsByWord: [String: Int] = [:]
        var totalWords = 0
        uniqueOrder.reserveCapacity(min(allTokens.count, maxUniqueDictionaryProbes))
        countsByWord.reserveCapacity(min(allTokens.count, maxUniqueDictionaryProbes))

        for token in allTokens {
            let word: String
            if allUppercase {
                word = String(token).lowercased()
            } else if token.first?.isUppercase == true {
                continue
            } else {
                word = String(token)
            }
            totalWords += 1
            if let existing = countsByWord[word] {
                countsByWord[word] = existing + 1
            } else if uniqueOrder.count < maxUniqueDictionaryProbes {
                uniqueOrder.append(word)
                countsByWord[word] = 1
            }
        }
        guard totalWords >= 4 else { return false }

        let recognizerInput: String
        if text.count > maxRecognizerChars {
            let prefix = text.prefix(maxRecognizerChars)
            recognizerInput = allUppercase ? prefix.lowercased() : String(prefix)
        } else {
            recognizerInput = allUppercase ? text.lowercased() : text
        }

        let english: Double = recognizerLock.withLock {
            sharedRecognizer.reset()
            sharedRecognizer.processString(recognizerInput)
            return sharedRecognizer.languageHypotheses(withMaximum: 3)[.english] ?? 0
        }
        // Tuned on drafts like "bhai order kal tak aa jayega" (English 0.00, half the words
        // unknown) against typo-heavy English ("statsu", "sayed": English 0.96).
        // The recognizer goes first: it's quick, and the dictionaries take a while on a long draft.
        guard english < 0.3 else { return false }

        // Deduplicated, frequency-weighted probe capped at `maxUniqueDictionaryProbes` unique words
        // with early exit once the 20% threshold is crossed or mathematically unreachable.
        var sampledTotal = 0
        for word in uniqueOrder {
            sampledTotal += countsByWord[word] ?? 0
        }
        guard sampledTotal > 0 else { return false }
        let denominator = Double(sampledTotal)
        var unknownWeight = 0
        var remainingWeight = sampledTotal
        for word in uniqueOrder {
            let weight = countsByWord[word] ?? 0
            remainingWeight -= weight
            if !SpellCheck.knows(word) {
                unknownWeight += weight
                if Double(unknownWeight) / denominator >= 0.2 { return true }
            } else if Double(unknownWeight + remainingWeight) / denominator < 0.2 {
                return false
            }
        }
        return Double(unknownWeight) / denominator >= 0.2
    }
}
