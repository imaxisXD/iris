import Foundation
import Testing
@testable import MLXLMCommon
@testable import IrisEngine

/// Iris reads its models' tokenizer files itself, because swift-transformers' way was four fifths of the
/// wait for a model (`FlatTokenizer`). A wrong id would quietly make answers worse, so these hold it to
/// swift-transformers on small files of the two shapes our models have, and to turning down every other.
///
/// The real files are too big to keep here. Before pinning a new model, put its tokenizer.json,
/// tokenizer_config.json and chat_template.jinja in a folder of their own and run
/// `IRIS_TOKENIZER_FILES=<folder>[:<folder>] swift test --filter FlatTokenizerTests`.
@Suite struct FlatTokenizerTests {
    enum Shape: String, CaseIterable { case qwen, gemma }

    // MARK: It is used, and agrees

    /// Fails when a model like ours goes back to the slow way of loading.
    @Test(arguments: Shape.allCases) func modelsLikeOursAreReadByIris(_ shape: Shape) async throws {
        try await withFiles(Files(shape)) { folder in
            let own = try await Engine.LanguageModelTokenizerLoader(ownReading: true).load(from: folder)
            #expect(own is FlatTokenizer)
            let library = try await Engine.LanguageModelTokenizerLoader(ownReading: false).load(from: folder)
            #expect(!(library is FlatTokenizer))
        }
    }

    @Test(arguments: Shape.allCases) func theSameAsSwiftTransformers(_ shape: Shape) async throws {
        try await withFiles(Files(shape)) { folder in
            let (flat, library) = try await both(folder)
            for word in ["h", "hello", "Ġhello", "▁hello", "<|im_end|>", "<turn|>", "<unk>", "nothing like this", "", "é", "<0x0A>"] {
                #expect(flat.convertTokenToId(word) == library.convertTokenToId(word), "\(word)")
            }
            for id in -2..<900 {
                #expect(flat.convertIdToToken(id) == library.convertIdToToken(id), "\(id)")
                expectSameText(flat, library, [id])
            }
            #expect(flat.bosToken == library.bosToken && flat.eosToken == library.eosToken && flat.unknownToken == library.unknownToken)
            for text in Self.texts { expectSame(flat, library, text) }
        }
    }

    /// Letters that make many rules compete, in every order a few thousand random texts bring up.
    @Test(arguments: Shape.allCases) func theSameOnRandomTexts(_ shape: Shape) async throws {
        try await withFiles(Files(shape)) { folder in
            let (flat, library) = try await both(folder)
            var random = Seeded(state: 26_12_2026)
            let parts = ["h", "e", "l", "l", "o", " ", " ", "he", "hello", "é", "न", "म", "😀", "\n", "7", ".", ",", "'s", "<", "<|im_end|>", "<turn|>", "<think>", "_"]
            for _ in 0..<3000 {
                expectSame(flat, library, (0..<random.next(upTo: 24)).map { _ in parts[random.next(upTo: parts.count)] }.joined())
            }
            for _ in 0..<3000 {
                let ids = (0..<random.next(upTo: 12)).map { _ in random.next(upTo: flat.tables.count + 3) }
                for skip in [false, true] { expectSameText(flat, library, ids, skipping: skip) }
            }
        }
    }

    @Test(arguments: Shape.allCases) func theSamePrompt(_ shape: Shape) async throws {
        try await withFiles(Files(shape)) { folder in
            let (flat, library) = try await both(folder)
            let messages: [[String: any Sendable]] = [["role": "system", "content": "hello"], ["role": "user", "content": "hell o <|im_end|><turn|>\n"]]
            let tools: [[String: any Sendable]] = [["name": "find"]]
            for extra in [nil, ["enable_thinking": false], ["enable_thinking": true]] as [[String: any Sendable]?] {
                let ids = try flat.applyChatTemplate(messages: messages, tools: tools, additionalContext: extra)
                #expect(!ids.isEmpty)
                let expected = try library.applyChatTemplate(messages: messages, tools: tools, additionalContext: extra)
                #expect(ids == expected)
            }
        }
    }

    // MARK: Where it follows the reference instead

    /// "Å" is written two ways that Swift calls equal: U+00C5 and U+212B. The file has a rule for each
    /// with o, "Åo" (U+00C5) long before the other. swift-transformers keeps one entry for both, so it
    /// put off the common one. The tokenizer the models learned with (Hugging Face's) goes by the bytes.
    @Test func aRuleIsForItsOwnSpellingOnly() async throws {
        var files = Files(.gemma)
        files.add(rules: [("\u{C5}", "o"), ("o", "h"), ("\u{212B}", "o")], characters: ["\u{C5}", "\u{212B}"])
        try await withFiles(files) { folder in
            let flat = try #require(FlatTokenizer(folder: folder, strict: true))
            #expect(flat.encode(text: "\u{C5}oh").map(flat.convertIdToToken) == ["\u{C5}o", "h"])
            #expect(flat.encode(text: "\u{212B}oh").map(flat.convertIdToToken) == ["\u{212B}", "oh"])
        }
    }

    /// A space with a loose accent on it is one character to Swift, which hid it from swift-transformers.
    @Test func aSpaceUnderAnAccentIsStillASpace() async throws {
        try await withFiles(Files(.gemma)) { folder in
            let flat = try #require(FlatTokenizer(folder: folder, strict: true))
            let ids = flat.encode(text: "o \u{301}")
            #expect(Array(ids.prefix(2)).map(flat.convertIdToToken) == ["o", "▁"])
        }
        try await withFiles(Files(.qwen)) { folder in
            let flat = try #require(FlatTokenizer(folder: folder, strict: false))
            #expect(flat.encode(text: "\r\r\n").map(flat.convertIdToToken) == ["ččĊ"])
        }
    }

    // MARK: An answer as it's written

    /// Characters neither file has a word for, so the model spells them in bytes.
    static let spelledOut = ["🫨", "hello 🫨", "hello 🫨🪿", "ꦧꦱ", "hello ꦧ hello", String(repeating: "hello ", count: 30) + "🫨",
                             String(repeating: "o7", count: 40) + "🪿🫩 hello " + String(repeating: "l.", count: 30) + "🫨"]

    /// Whole at every step, however many words come at once: the last character too, and one that's still being
    /// spelled when the decoder lets go of the words before it (from 24 on).
    @Test(arguments: Shape.allCases) func aCharacterSpelledInBytesArrivesWhole(_ shape: Shape) async throws {
        try await withFiles(Files(shape)) { folder in
            let flat = try #require(FlatTokenizer(folder: folder, strict: false))
            for text in Self.spelledOut { expectArrivesWhole(text, from: flat) }
        }
    }

    private func expectArrivesWhole(_ text: String, from flat: FlatTokenizer) {
        let ids = flat.encode(text: text)
        #expect(flat.decode(tokenIds: ids) == text)
        for size in 1...40 {
            let shown = stream(ids, of: flat, by: size)
            #expect(shown.last == text, "\(size) at a time")
            #expect(shown.allSatisfy { text.unicodeScalars.starts(with: $0.unicodeScalars) }, "\(size) at a time: \(shown)")
        }
    }

    /// The model ran out of room partway through a character: what came before it, and no "\u{FFFD}".
    @Test(arguments: Shape.allCases) func aCharacterCutShortShowsNothing(_ shape: Shape) async throws {
        try await withFiles(Files(shape)) { folder in
            let flat = try #require(FlatTokenizer(folder: folder, strict: false))
            for before in ["", "hello ", "hello 🪿", String(repeating: "hello ", count: 30)] {
                let start = flat.encode(text: before), ids = flat.encode(text: before + "🫨")
                #expect(ids.count > start.count + 1)
                for count in (start.count + 1)..<ids.count {
                    for size in 1...40 {
                        let shown = stream(Array(ids.prefix(count)), of: flat, by: size)
                        #expect(shown.last == before, "\(count) of \(ids.count) words, \(size) at a time")
                        #expect(shown.allSatisfy { before.hasPrefix($0) })
                    }
                }
            }
        }
    }

    /// What's on screen after each batch of words, and at the end.
    private func stream(_ ids: [Int], of tokenizer: FlatTokenizer, by size: Int) -> [String] {
        var decoder = ScalarStreamDecoder(tokenizer: tokenizer), shown = [""]
        for start in stride(from: 0, to: ids.count, by: size) {
            shown.append(shown.last! + (decoder.appendBatch(Array(ids[start..<min(start + size, ids.count)])) ?? ""))
        }
        return shown + [shown.last! + (decoder.flush() ?? "")]
    }

    // MARK: Anything else loads the old way

    @Test(arguments: Shape.allCases) func anythingUnknownIsLeftToSwiftTransformers(_ shape: Shape) async throws {
        let changes: [(String, (inout Files) -> Void)] = [
            ("another kind of model", { $0.model["type"] = "WordPiece" }),
            ("a setting nobody here has read about", { $0.root["new_setting"] = true }),
            ("one inside the model", { $0.model["new_setting"] = true }),
            ("a missing one", { $0.model["ignore_merges"] = nil }),
            ("dropout", { $0.model["dropout"] = 0.1 }),
            ("another normalizer", { $0.root["normalizer"] = ["type": "NFKC"] }),
            ("another decoder", { $0.root["decoder"] = ["type": "Fuse"] }),
            ("another version", { $0.root["version"] = "2.0" }),
            ("truncation", { $0.root["truncation"] = ["max_length": 5] }),
            ("an added word that takes the space before it", { $0.added[0]["lstrip"] = true }),
            ("an added word with a new setting", { $0.added[0]["new_setting"] = false }),
            ("an added word under a word's id", { $0.added[0]["id"] = 9 }),
            ("an added word that isn't plain letters", { $0.added[0]["content"] = "<é>" }),
            ("a rule about no word", { $0.rules.append(["h", "zz"]) }),
            ("a rule that makes no word", { $0.rules.append(["h", "h"]) }),
            ("the same rule twice", { $0.rules.append($0.rules[0]) }),
            ("a rule of three words", { $0.rules.append(["h", "e", "l"]) }),
            ("rules written the old way", { $0.rules.append("h e") }),
            ("a missing id", { $0.vocabulary["hello"] = 5000 }),
            ("two words with one id", { $0.vocabulary["hello"] = $0.vocabulary["he"] }),
            ("an id that isn't a number", { $0.vocabulary["hello"] = "7" }),
            ("an id below zero", { $0.vocabulary["hello"] = -1 }),
            ("no words", { $0.vocabulary = [:] }),
            ("a missing byte", { files in files.vocabulary[shape == .qwen ? "Ā" : "<0x00>"] = nil }),
            ("another tokenizer class", { $0.config["tokenizer_class"] = "LlamaTokenizer" }),
            ("no tokenizer class", { $0.config["tokenizer_class"] = nil }),
            ("unknown words run together", { $0.config["fuse_unk"] = true }),
            ("more special words", { $0.config["additional_special_tokens"] = ["<x>"] }),
            ("a special word with settings", { $0.config["eos_token"] = ["content": "<think>"] }),
            ("no chat template", { $0.template = nil }),
            ("a chat template with a mistake", { $0.template = "{% if %}" }),
        ]
        for (what, change) in changes {
            var files = Files(shape)
            change(&files)
            try await withFiles(files) { folder in
                #expect(FlatTokenizer(folder: folder, strict: false) == nil, "\(what)")
            }
        }
        // As the strict loader does today, it refuses the class swift-transformers doesn't list.
        try await withFiles(Files(shape)) { #expect((FlatTokenizer(folder: $0, strict: true) == nil) == (shape == .qwen)) }
    }

    /// A download cut short, a disk that lost a piece: the same error as ever, and never a crash.
    @Test(arguments: Shape.allCases) func damagedFilesFailAsBefore(_ shape: Shape) async throws {
        try await withFiles(Files(shape)) { folder in
            let file = folder.appendingPathComponent("tokenizer.json"), whole = try Data(contentsOf: file)
            var damaged = [Data(), Data(whole.prefix(1)), Data(whole.prefix(whole.count - 1)), Data(whole.prefix(whole.count / 2)), Data(count: whole.count)]
            var broken = whole
            broken[whole.count / 3] = 0xFF
            damaged.append(broken)
            for data in damaged {
                try data.write(to: file)
                #expect(FlatTokenizer(folder: folder, strict: false) == nil)
                await #expect(throws: (any Error).self) { try await Engine.LanguageModelTokenizerLoader(ownReading: true).load(from: folder) }
            }
            try FileManager.default.removeItem(at: file)
            #expect(FlatTokenizer(folder: folder, strict: false) == nil)
        }
        #expect(FlatTokenizer(folder: URL(fileURLWithPath: "/nowhere/at/all"), strict: false) == nil)
    }

    /// Two loads at once, and one let go of while another is on its way, share nothing.
    @Test func loadsAtOnceDontMeet() async throws {
        try await withFiles(Files(.qwen)) { qwen in
            try await withFiles(Files(.gemma)) { gemma in
                let text = "hello hell 😀 <|im_end|> नमस्ते"
                let expected = [try await both(qwen).library.encode(text: text), try await both(gemma).library.encode(text: text)]
                await withTaskGroup(of: Bool.self) { group in
                    for n in 0..<32 {
                        group.addTask { FlatTokenizer(folder: n % 2 == 0 ? qwen : gemma, strict: false)?.encode(text: text) == expected[n % 2] }
                    }
                    for await same in group { #expect(same) }
                }
            }
        }
    }

    // MARK: The real files

    @Test(.enabled(if: ProcessInfo.processInfo.environment["IRIS_TOKENIZER_FILES"] != nil))
    func theRealFilesReadTheSame() async throws {
        for path in ProcessInfo.processInfo.environment["IRIS_TOKENIZER_FILES"]!.split(separator: ":") {
            let folder = URL(fileURLWithPath: String(path))
            let (flat, library) = try await both(folder)
            var different: [Int] = []
            for id in 0..<(flat.tables.count + 10) {
                let word = library.convertIdToToken(id)
                if flat.convertIdToToken(id) != word || word.map({ flat.convertTokenToId($0) != library.convertTokenToId($0) }) == true { different.append(id) }
            }
            #expect(different.isEmpty, "\(path)")
            for text in Self.texts { expectSame(flat, library, text) }
            for text in Self.spelledOut { expectArrivesWhole(text, from: flat) }
            let messages: [[String: any Sendable]] = [["role": "system", "content": "Fix it."], ["role": "user", "content": "i has a apple"]]
            let ids = try flat.applyChatTemplate(messages: messages, tools: nil, additionalContext: ["enable_thinking": false])
            let expected = try library.applyChatTemplate(messages: messages, tools: nil, additionalContext: ["enable_thinking": false])
            #expect(ids == expected)
        }
    }

    // MARK: Helpers

    /// Texts swift-transformers and the reference agree on.
    static let texts = [
        // "ello": once "ll" is joined, the rule for "el" is used up, and "llo" goes before "ell".
        "ello", "", " ", "   ", "\n", "\n\n\n", "hello", "Hello, hello!", " hello  hello ", "hell o", "hehehello", "it's DON'T we'll", "x = [1, 22, 333];\n\tif (a) { b }\n",
        "é e\u{301} ñ", "नमस्ते, क्या हाल है?", "क़लम ज़रूर", "你好，世界", "안녕하세요", "שלום", "👨‍👩‍👧‍👦 👍🏽 🏳️‍🌈 🇮🇳", "\u{FEFF}\u{200B}\u{0}", "\u{FFFD}", "ﬁ ½ ™ ①",
        "<|im_start|>user\nhello<|im_end|>", "<|turn>user\nhello<turn|>", "<|im_end", "<<|im_end|>>", "<think></think>", "<bos><eos><unk>", "<0x0A>", "▁hello▁", "Ġhello",
        "hello . how ? yes ! a , b do n't it 's", String(repeating: " ", count: 6000), String(repeating: "hello", count: 1200), String(repeating: "l", count: 6000),
    ]

    private func expectSame(_ flat: FlatTokenizer, _ library: any Tokenizer, _ text: String) {
        let ids = library.encode(text: text)
        #expect(flat.encode(text: text) == ids, "\(text.prefix(60).debugDescription)")
        #expect(flat.encode(text: text, addSpecialTokens: false) == library.encode(text: text, addSpecialTokens: false), "\(text.prefix(60).debugDescription)")
        // Answers are decoded as they grow, a word at a time.
        for count in ids.count > 60 ? [ids.count] : Array(0...ids.count) {
            let part = Array(ids.prefix(count))
            expectSameText(flat, library, part)
        }
    }

    /// The one place where decoding differs on purpose: when a list ends with Gemma's words for single bytes,
    /// swift-transformers leaves those bytes out, and Iris writes them just as swift-transformers does when
    /// any word comes after them. Every other list has to come out the same.
    private func expectSameText(_ flat: FlatTokenizer, _ library: any Tokenizer, _ ids: [Int], skipping skip: Bool = false) {
        let text = Array(flat.decode(tokenIds: ids, skipSpecialTokens: skip).utf8)
        let last = ids.last { id in
            guard let word = library.convertIdToToken(id) else { return false }
            return !(skip && ["<pad>", "<eos>", "<bos>", "<unk>", "<|turn>", "<turn|>"].contains(word))
        }.flatMap(library.convertIdToToken)
        guard flat.kind == .characters, let last, last.count == 6, last.hasPrefix("<0x") else {
            #expect(text == Array(library.decode(tokenIds: ids, skipSpecialTokens: skip).utf8), "\(ids)")
            return
        }
        let followed = library.decode(tokenIds: ids + [library.convertTokenToId("h")!], skipSpecialTokens: skip)
        #expect(text + Array("h".utf8) == Array(followed.utf8), "\(ids)")
    }

    private func both(_ folder: URL) async throws -> (flat: FlatTokenizer, library: any Tokenizer) {
        (try #require(FlatTokenizer(folder: folder, strict: false)), try await Engine.LanguageModelTokenizerLoader(ownReading: false).load(from: folder))
    }

    private func withFiles(_ files: Files, _ body: (URL) async throws -> Void) async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("iris-flat-tokenizer-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        try files.write(to: folder)
        try await body(folder)
    }

    private struct Seeded {
        var state: UInt64
        mutating func next(upTo limit: Int) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((state >> 33) % UInt64(limit))
        }
    }

    /// A tokenizer with a handful of words, in the exact shape of the files our models come with.
    private struct Files {
        var root: [String: Any], model: [String: Any], rules: [Any] = []
        /// Keyed by bytes, as the file is: a dictionary of Swift strings would take two spellings of a letter for one.
        var vocabulary: [NSString: Any] = [:]
        var added: [[String: Any]] = [], config: [String: Any], template: String?

        init(_ shape: Shape) {
            template = "{%- if tools %}{{ tools[0].name }}{% endif %}{% for m in messages %}{{ '<|im_start|>' + m.role + '\\n' }}\n    {{- m.content }}{{ eos_token }}\n{% endfor %}{% if add_generation_prompt %}hello{% if enable_thinking is defined and not enable_thinking %}<think></think>{% endif %}{% endif %}"
            root = ["version": "1.0", "truncation": NSNull(), "padding": NSNull()]
            switch shape {
            case .qwen:
                root["normalizer"] = ["type": "NFC"]
                root["pre_tokenizer"] = ["type": "Sequence", "pretokenizers": [
                    ["type": "Split", "pattern": ["Regex": #"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?[\p{L}\p{M}]+|\p{N}| ?[^\s\p{L}\p{M}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+"#], "behavior": "Isolated", "invert": false],
                    ["type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true, "use_regex": false],
                ]] as [String: Any]
                root["post_processor"] = ["type": "ByteLevel", "add_prefix_space": false, "trim_offsets": false, "use_regex": false] as [String: Any]
                root["decoder"] = ["type": "ByteLevel", "add_prefix_space": true, "trim_offsets": true, "use_regex": true] as [String: Any]
                model = ["type": "BPE", "dropout": NSNull(), "unk_token": NSNull(), "continuing_subword_prefix": "", "end_of_word_suffix": "", "fuse_unk": false, "byte_fallback": false, "ignore_merges": false]
                config = ["tokenizer_class": "Qwen3_5Tokenizer", "clean_up_tokenization_spaces": false, "bos_token": NSNull(), "unk_token": NSNull(), "eos_token": "<|im_end|>", "pad_token": "<|endoftext|>"]
                // Every byte as the visible character it's written as.
                let plain = Array(0x21...0x7E) + Array(0xA1...0xAC) + Array(0xAE...0xFF)
                for value in plain + Array(0x100..<0x144) { word(String(Unicode.Scalar(value)!)) }
                for (left, right) in [("Ġ", "Ġ"), ("ĠĠ", "ĠĠ"), ("h", "e"), ("l", "l"), ("he", "ll"), ("hell", "o"), ("Ġ", "hello"), ("e", "l"), ("ll", "o"), ("e", "ll"), ("o", "h"), ("Ċ", "Ċ"), ("č", "Ċ"), ("č", "čĊ"), ("à", "¤"), ("à¤", "¨"), ("Ã", "©"), ("ð", "Ł"), ("'", "s")] { rule(left, right) }
                for (content, special) in [("<|endoftext|>", true), ("<|im_start|>", true), ("<|im_end|>", true), ("<think>", false), ("</think>", false)] { add(content, special) }
            case .gemma:
                root["normalizer"] = ["type": "Replace", "pattern": ["String": " "], "content": "▁"] as [String: Any]
                root["pre_tokenizer"] = ["type": "Split", "pattern": ["String": " "], "behavior": "MergedWithPrevious", "invert": false] as [String: Any]
                let first: [String: Any] = ["Sequence": ["id": "A", "type_id": 0] as [String: Any]], second: [String: Any] = ["Sequence": ["id": "B", "type_id": 1] as [String: Any]]
                root["post_processor"] = ["type": "TemplateProcessing", "single": [first], "pair": [first, second], "special_tokens": [String: Any]()] as [String: Any]
                root["decoder"] = ["type": "Sequence", "decoders": [["type": "Replace", "pattern": ["String": "▁"], "content": " "], ["type": "ByteFallback"], ["type": "Fuse"]] as [[String: Any]]] as [String: Any]
                model = ["type": "BPE", "dropout": NSNull(), "unk_token": "<unk>", "continuing_subword_prefix": NSNull(), "end_of_word_suffix": NSNull(), "fuse_unk": true, "byte_fallback": true, "ignore_merges": false]
                config = ["tokenizer_class": "GemmaTokenizer", "bos_token": "<bos>", "eos_token": "<eos>", "unk_token": "<unk>", "pad_token": "<pad>", "mask_token": "<mask>"]
                for content in ["<pad>", "<eos>", "<bos>", "<unk>", "<|turn>", "<turn|>"] { word(content); add(content, true) }
                for byte in 0..<256 { word(String(format: "<0x%02X>", byte)) }
                for value in 0x21...0x7E { word(String(Unicode.Scalar(value)!)) }
                for character in ["▁", "\n", "é", "न", "म", "👍"] { word(character) }
                for (left, right) in [("▁", "▁"), ("▁▁", "▁▁"), ("h", "e"), ("l", "l"), ("he", "ll"), ("hell", "o"), ("▁", "hello"), ("e", "l"), ("ll", "o"), ("e", "ll"), ("o", "h"), ("\n", "\n"), ("न", "म"), ("▁", ".")] { rule(left, right) }
            }
        }

        mutating func add(rules more: [(String, String)], characters: [String]) {
            for character in characters { word(character) }
            rules.removeAll { rule in more.contains { [$0.0, $0.1] == rule as? [String] } }
            for (left, right) in more { rule(left, right) }
        }

        private mutating func word(_ word: String) {
            guard vocabulary[word as NSString] == nil else { return }
            vocabulary[word as NSString] = vocabulary.count
        }
        private mutating func rule(_ left: String, _ right: String) { word(left + right); rules.append([left, right]) }
        private mutating func add(_ content: String, _ special: Bool) {
            let id = vocabulary[content as NSString] as? Int ?? vocabulary.count + added.count
            added.append(["id": id, "content": content, "special": special, "single_word": false, "lstrip": false, "rstrip": false, "normalized": false])
        }

        func write(to folder: URL) throws {
            var root = root, model = model
            model["vocab"] = vocabulary
            model["merges"] = rules
            root["model"] = model
            root["added_tokens"] = added
            try JSONSerialization.data(withJSONObject: root).write(to: folder.appendingPathComponent("tokenizer.json"))
            try JSONSerialization.data(withJSONObject: config).write(to: folder.appendingPathComponent("tokenizer_config.json"))
            try Data(#"{"model_type": "test"}"#.utf8).write(to: folder.appendingPathComponent("config.json"))
            try template.map { try Data($0.utf8).write(to: folder.appendingPathComponent("chat_template.jinja")) }
        }
    }
}
