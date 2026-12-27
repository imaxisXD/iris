import Foundation

/// What the user asked for. `fix` is the minimal-edit proofread; everything else is a tone rewrite.
public struct Mode: Hashable, Codable, Sendable, Identifiable {
    public let id: String
    public let label: String
    /// Extra guidance for tone rewrites. Empty for `fix`.
    public let instruction: String

    public init(id: String, label: String, instruction: String) {
        self.id = id
        self.label = label
        self.instruction = instruction
    }

    public var isFix: Bool { id == Mode.fix.id }

    public static let fix = Mode(id: "fix", label: "Fix", instruction: "")

    public static let professional = Mode(id: "professional", label: "Professional",
        instruction: "Sound clear and professional, like a capable colleague. Not stiff or flowery: no \"I hope this finds you well\", no \"kindly\". Professional changes how a thing is said, never whether it is said: a complaint, a disagreement, a refusal, frustration, an apology, thanks, and a courtesy like \"I know it's late\" all stay, put calmly and plainly. Never drop a point because it is blunt, and never soften a complaint into a request. Keep the point, not the wording: say each point in plain professional words, turning slang, sarcasm, insults and filler words like \"really\" or \"super\" into calm, direct language, so it reads as a colleague wrote it, not as the draft with its spelling fixed.")
    // Warmth from words, not emoji: in work email, smileys lowered perceived competence
    // without raising warmth (Glikson et al., 2017); affiliative humor helps, sarcasm hurts.
    public static let friendly = Mode(id: "friendly", label: "Friendly",
        instruction: "Sound warm and easygoing, like a teammate people enjoy working with. Use contractions and plain, everyday words. Show warmth with words, never emoji: every rewrite gets one warm touch, such as a thanks, a word of acknowledgment, or a friendly opener like \"Hey\" or \"Quick heads-up:\". When the message is routine, one light, good-natured turn of phrase can make it friendlier; leave it out for bad news, apologies, complaints, or anything urgent, and never use sarcasm or joke about anyone. At most one exclamation mark. No filler openers like \"Hope you're doing well\". Be warm in the wording, never by hedging: if it says something will happen, it still will.")
    public static let concise = Mode(id: "concise", label: "Shorter",
        instruction: "Make it as short as possible by cutting filler words and repetition. Every fact, question, request, and condition stays.")
    public static let clearer = Mode(id: "clearer", label: "Clearer",
        instruction: "Restructure it so the reader knows what to do on the first read: put the main point or request in the first sentence, then the details. Split long sentences, use everyday words, and use a short list when there are several items or steps.")
    public static let funny = Mode(id: "funny", label: "Funny",
        instruction: "Add one light, good-natured touch of humor beside the message and change nothing else: keep the message's own words, and invent no facts or details. Never joke about people, mistakes, or anything sensitive. When humor doesn't fit (bad news, an apology, a complaint), only tidy the message.")

    public static let builtInTones: [Mode] = [professional, friendly, concise, clearer, funny]

    /// Tones people add in Settings get ids with this prefix, so they never take a built-in's.
    public static let customPrefix = "custom-"
    public var isCustom: Bool { id.hasPrefix(Mode.customPrefix) }
}

/// One chat turn, independent of the model library so prompts stay testable.
public struct PromptTurn: Equatable, Sendable {
    public enum Role: String, Sendable { case system, user, assistant }
    public let role: Role
    public let content: String
    public init(_ role: Role, _ content: String) {
        self.role = role
        self.content = content
    }
}

public enum Prompts {
    /// What Fix wraps a draft in (and what `FixGuard.clean` takes off if the model copies it).
    static let messageTags = (open: "<message>", close: "</message>")

    /// How a draft is handed to the model in Fix: between tags, so a draft that reads like a
    /// request ("write a reply to…") is corrected rather than answered.
    static func fixInput(_ text: String) -> String {
        "\(messageTags.open)\n\(text)\n\(messageTags.close)"
    }

    /// Iris's trained models are asked in a few lines: what they were taught does the rest, and a
    /// short prompt is quick to read on a slow Mac. These are the exact words they were trained
    /// and judged with; change them and the training no longer matches.
    public static let fixSystem = "Proofread the message between <message> and </message>. Correct only clear mistakes in spelling, grammar, capitalization and punctuation. Change nothing else: keep the writer's words, style, short forms, emoji, numbers and line breaks. Copy placeholders like \(Protector.placeholder(1)) exactly once. If there are no mistakes, return the message exactly as it is. Reply with only the corrected message."

    /// Unified v0.8.0 Hybrid Edit-only Fix system prompt (1 shared KV slot for 1-chunk, `>=2`-chunk
    /// `§1..§n`, and unmarked plain-Fix fallback). Matches `train_c1_colab.py` verbatim.
    public static let trainedEditFixSystem = "Proofread the message between <message> and </message>. Correct only clear mistakes in spelling, grammar, capitalization and punctuation. Change nothing else: keep the writer's words, style, short forms, emoji, numbers and line breaks. Copy placeholders like \(Protector.placeholder(1)) exactly once. If there are no mistakes, reply with only ✓. If the message has numbered parts starting with §1, reply only with the changed parts as \"§k corrected text\", one per line; otherwise reply with only the corrected message."

    public static func fixTurns(
        for text: String,
        editFix: Bool = false,
        markedChunks: [FixChunk]? = nil
    ) -> [PromptTurn] {
        if editFix {
            let userContent = markedChunks.map { FixChunker.formatMarkedInput($0) } ?? fixInput(text)
            return [PromptTurn(.system, trainedEditFixSystem), PromptTurn(.user, userContent)]
        }
        return [PromptTurn(.system, fixSystem), PromptTurn(.user, fixInput(text))]
    }

    /// Fix for a draft that is mostly another language (usually Hindi, romanized or in
    /// Devanagari). Asked for explicitly because small models often return romanized Hindi
    /// untouched when the Fix prompt only mentions it.
    public static let translateSystem = """
    The user's message is written in Hindi, usually in Latin letters (Hinglish), sometimes in Devanagari. Translate it into natural English.

    - Keep the meaning, facts, names, numbers, and requests exactly. Keep commitments as firm as written.
    - Keep who does what: "bhej dena" asks the reader to send; "bhej dunga" means the writer will send.
    - Keep the tone: a casual message stays casual. Don't add greetings or sign-offs.
    - Placeholders like \(Protector.placeholder(1)) stand for names, links, and code. Copy every placeholder exactly once, in the same place.
    - Reply with only the English translation: no Hindi words, no quotes, no labels, no explanation.
    """

    public static func translateTurns(for text: String) -> [PromptTurn] {
        [PromptTurn(.system, translateSystem),
         PromptTurn(.user, "maine invoice bhej diya hai, kal tak payment aa jayega"),
         PromptTurn(.assistant, "I've sent the invoice, the payment will come by tomorrow"),
         PromptTurn(.user, text)]
    }

    public static func toneSystem(_ mode: Mode, styleRules: [String] = []) -> String {
        "Rewrite the message in a \(mode.label.lowercased()) tone. \(mode.instruction)\nKeep every point of the draft and add nothing. Keep who does what, and keep questions as questions. Fix grammar and spelling. Copy placeholders like \(Protector.placeholder(1)) exactly once. No em dashes. Reply with only the rewritten message."
            + styleSection(styleRules)
    }

    /// The writer's own rules, in their words ("keep my lowercase", "never 'kindly'").
    /// They shape the style; the meaning rules above still win.
    static func styleSection(_ rules: [String]) -> String {
        let clean = rules.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        guard !clean.isEmpty else { return "" }
        return "\n\nThe writer's own style. Follow it unless it would change the meaning:\n"
            + clean.map { "- \($0)" }.joined(separator: "\n")
    }

    public static func toneTurns(for text: String, mode: Mode, styleRules: [String] = []) -> [PromptTurn] {
        [PromptTurn(.system, toneSystem(mode, styleRules: styleRules)), PromptTurn(.user, text)]
    }

    /// Room for the answer: roughly the input again plus headroom, capped for safety. A cap, not a
    /// length: an answer that reaches it was cut off (`TextStreamEvent.truncated`).
    public static func maxTokens(for text: String, mode: Mode, markedEditFix: Bool = false) -> Int {
        let usual = max(16, text.count / 3)
        let factor: Double = mode.isFix ? 1.6 : mode.id == Mode.concise.id ? 1.35 : 2.2
        func room(_ tokens: Int, cap: Int) -> Int { min(cap, Int(Double(tokens) * factor) + 48) }
        // A marked Fix answers with the parts it changed only.
        if mode.isFix, markedEditFix { return room(usual, cap: 1280) }
        let dense = denseTokens(in: text)
        return dense > usual ? room(dense, cap: max(2048, dense * 3 / 2)) : room(usual, cap: 2048)
    }

    /// About how many tokens `text` is where a third of its letters would be far too few: Chinese,
    /// Japanese and Korean, where a sign is most of a token and about one of English, and lists of
    /// prices and part numbers, where every digit and mark is one. Less than that third for ordinary
    /// writing, which keeps the room it had: on a PC that also decides how much memory is set aside.
    static func denseTokens(in text: String) -> Int {
        var quarters = 0
        for scalar in text.unicodeScalars {
            switch scalar.value {
            case 0x20, 0x41...0x5A, 0x61...0x7A: quarters += 1
            case ..<0x80: quarters += 4
            case 0x2E80...0x9FFF, 0xAC00...0xD7AF, 0xF900...0xFAFF, 0xFF00...0xFFEF, 0x20000...0x3FFFF: quarters += 3
            default: break
            }
        }
        return quarters / 4
    }

    /// Room for a second go at an answer that was cut off at `limit`: twice as much, as far as the
    /// smallest model window (Windows') holds it beside the draft. Nil when that's hardly more, so
    /// nobody waits again for the same ending.
    static func moreTokens(than limit: Int, for text: String) -> Int? {
        let window = LlamaContextPlan.fullContextTokens - 256
        let more = min(limit * 2, window - max(text.count / 3, denseTokens(in: text)))
        return more >= limit * 5 / 4 ? more : nil
    }
}
