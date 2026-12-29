import Foundation
import Jinja
import yyjson

/// Turns text into a model's word numbers and back, for the two kinds of tokenizer Iris's models use
/// (`Kind`). It does what swift-transformers' `PreTrainedTokenizer` does and gives the same ids, text and
/// prompts, but is ready in a tenth of the time (see `WordTables`).
///
/// It only takes files it knows completely. `init` returns nil for a file with any other setting, an
/// extra or a missing field, a damaged list, or a tokenizer class it wasn't written for, and
/// `Engine.LanguageModelTokenizerLoader` then loads the same folder with swift-transformers, errors and
/// all. So a new model can't be read wrongly here, only more slowly. `FlatTokenizerTests` compares the
/// two libraries; run it on a new model's own files before pinning them (`IRIS_TOKENIZER_FILES`).
///
/// It parts with swift-transformers in two things, on purpose. It works on bytes, as the tokenizer the models
/// were trained with (Hugging Face's own) does. swift-transformers works on Swift strings, where an accent
/// belongs to the character before it and two spellings of one letter are equal. So with an accent on its own
/// after a space or a sign, letters like Å (U+212B) in Gemma, or "\r\r\n" in Qwen, it splits or joins the text
/// differently, and it writes Gemma's word for "space, accent" with a ▁ in it. Here those come out as the
/// models learned them. Ordinary text got the same ids from both in every language tried (18).
/// And going back to text it writes the bytes a list of Gemma's words ends with, which swift-transformers
/// leaves out, so an answer's last character arrives when it's one Gemma spells in bytes.
///
/// Nothing changes after `init`, so any number of threads can use one, and each load has its own.
final class FlatTokenizer: Sendable {
    enum Kind: Sendable {
        /// Qwen: the text is composed (NFC), split into words by a pattern, and joined up from its bytes,
        /// each written as one visible character.
        case bytes
        /// Gemma: spaces become ▁ and the whole text is joined up from its characters. One the model
        /// doesn't know is spelled out in bytes (`<0xF0>`).
        case characters
    }

    let kind: Kind
    let tables: WordTables
    let bosToken: String?
    let eosToken: String?
    let unknownToken: String?

    private let unknownID: Int?
    /// Words matched whole before anything else, longest first.
    private let added: [(content: [UInt8], id: Int)]
    private let addedIDs: Set<Int>
    private let specialIDs: Set<Int>
    /// The word for each byte: its visible character (`bytes`) or its `<0x..>` (`characters`).
    private let byteWords: [Int32]
    private let tidiesSpaces: Bool
    private let template: Template
    private let templateTokens: [String: Value]

    // MARK: Reading the files

    /// Reads `tokenizer.json`, `tokenizer_config.json` and the chat template in `folder`. Nil when any of
    /// them holds something this wasn't written for.
    convenience init?(folder: URL, strict: Bool) {
        // The settings first: they're small, and rule most other models out.
        guard let settings = Settings(folder: folder), settings.isKnown(strict: strict),
            let template = try? Template(settings.template, with: .init(lstripBlocks: true, trimBlocks: true)),
            let words = JSON.read(folder.appendingPathComponent("tokenizer.json"), Words.init(file:))
        else { return nil }
        self.init(words, settings, template)
    }

    private init(_ words: Words, _ settings: Settings, _ template: Template) {
        kind = words.kind
        tables = words.tables
        byteWords = words.byteWords
        added = words.added
        addedIDs = Set(words.added.map(\.id))
        specialIDs = words.specialIDs
        bosToken = settings.tokens["bos_token"]
        eosToken = settings.tokens["eos_token"]
        unknownToken = settings.tokens["unk_token"]
        unknownID = unknownToken.flatMap { words.tables.id(of: $0) }
        tidiesSpaces = settings.tidiesSpaces
        self.template = template
        templateTokens = settings.tokens.mapValues { .string($0) }
    }

    // MARK: Text to ids

    /// The pattern in `Kind.bytes`' shape. It splits any text whole: every character is in one match.
    private static let pieces = try! NSRegularExpression(
        pattern: #"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?[\p{L}\p{M}]+|\p{N}| ?[^\s\p{L}\p{M}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+"#)

    /// Neither kind of tokenizer adds words of its own at the start or end, so `addSpecialTokens` changes nothing.
    func encode(text: String, addSpecialTokens: Bool) -> [Int] {
        var text = text
        return text.withUTF8 { bytes in
            var ids: [Int] = []
            ids.reserveCapacity(bytes.count / 3 + 8)
            var joiner = WordTables.Joiner(tables), symbols: [Int32] = []
            var start = 0, at = 0
            while at < bytes.count {
                guard let word = addedWord(in: bytes, at: at) else { at += 1; continue }
                encode(UnsafeBufferPointer(rebasing: bytes[start..<at]), &joiner, &symbols, into: &ids)
                ids.append(word.id)
                at += word.content.count
                start = at
            }
            encode(UnsafeBufferPointer(rebasing: bytes[start...]), &joiner, &symbols, into: &ids)
            return ids
        }
    }

    private func addedWord(in bytes: UnsafeBufferPointer<UInt8>, at start: Int) -> (content: [UInt8], id: Int)? {
        // Every one the models have starts with "<", so this is nearly always the only comparison.
        added.first { word in
            guard bytes[start] == word.content[0], start + word.content.count <= bytes.count else { return false }
            return memcmp(bytes.baseAddress! + start, word.content, word.content.count) == 0
        }
    }

    /// Text between two added words.
    private func encode(
        _ text: UnsafeBufferPointer<UInt8>, _ joiner: inout WordTables.Joiner, _ symbols: inout [Int32], into ids: inout [Int]
    ) {
        guard !text.isEmpty else { return }
        switch kind {
        case .bytes:
            let composed = String(decoding: text, as: UTF8.self).precomposedStringWithCanonicalMapping as NSString
            Self.pieces.enumerateMatches(in: composed as String, range: NSRange(location: 0, length: composed.length)) { match, _, _ in
                guard let match else { return }
                symbols.removeAll(keepingCapacity: true)
                for byte in composed.substring(with: match.range).utf8 { symbols.append(byteWords[Int(byte)]) }
                joiner.join(&symbols)
                for symbol in symbols { ids.append(Int(symbol)) }
            }
        case .characters:
            symbols.removeAll(keepingCapacity: true)
            var at = 0
            while at < text.count {
                let length = Self.length(of: text[at])
                if text[at] == UInt8(ascii: " ") {
                    symbols.append(Self.space.withUnsafeBufferPointer { symbol(for: $0) })
                } else {
                    symbols.append(symbol(for: UnsafeBufferPointer(rebasing: text[at..<(at + length)])))
                }
                at += length
            }
            joiner.join(&symbols)
            for symbol in symbols {
                if symbol >= 0 { ids.append(Int(symbol)); continue }
                for byte in UTF8.encode(Unicode.Scalar(UInt32(-1 - symbol))!)! { ids.append(Int(byteWords[Int(byte)])) }
            }
        }
    }

    /// A character's word, or -1 minus the character when the model has no word for it.
    private func symbol(for character: UnsafeBufferPointer<UInt8>) -> Int32 {
        if let id = tables.id(of: character) { return Int32(id) }
        return -1 - Int32(String(decoding: character, as: UTF8.self).unicodeScalars.first!.value)
    }

    private static let space: [UInt8] = Array("▁".utf8)

    /// How many bytes the UTF-8 character starting with this one has.
    private static func length(of first: UInt8) -> Int {
        first < 0x80 ? 1 : first < 0xE0 ? 2 : first < 0xF0 ? 3 : 4
    }

    // MARK: Ids to text

    /// Ids the model doesn't have are left out.
    func decode(tokenIds: [Int], skipSpecialTokens: Bool) -> String {
        var text: [UInt8] = [], pending: [UInt8] = []
        // Bytes that don't make up a whole character come out as U+FFFD, each run of them on its own.
        func flush() {
            guard !pending.isEmpty else { return }
            text.append(contentsOf: String(decoding: pending, as: UTF8.self).utf8)
            pending.removeAll(keepingCapacity: true)
        }
        for id in tokenIds where id >= 0 && id < tables.count && !(skipSpecialTokens && specialIDs.contains(id)) {
            tables.withWord(id) { word in
                switch kind {
                case .bytes where !addedIDs.contains(id):
                    _ = Self.bytes(of: word) { pending.append($0) }
                case .bytes:
                    flush()
                    text.append(contentsOf: word)
                case .characters:
                    if let byte = Self.byte(spelledBy: word) {
                        pending.append(byte)
                    } else {
                        flush()
                        Self.append(word, withSpacesTo: &text)
                    }
                }
            }
        }
        // Also the bytes a list of Gemma's words ends with, which swift-transformers leaves out: they can be a
        // whole character (🫨), and one still being spelled has to show as U+FFFD for `ScalarStreamDecoder` to wait.
        flush()
        let decoded = String(decoding: text, as: UTF8.self)
        return tidiesSpaces ? Self.tidied(decoded) : decoded
    }

    /// Adds a `Kind.characters` word, its ▁ as spaces.
    private static func append(_ word: UnsafeBufferPointer<UInt8>, withSpacesTo text: inout [UInt8]) {
        var at = 0
        while at < word.count {
            if word[at] == space[0], at + 2 < word.count, word[at + 1] == space[1], word[at + 2] == space[2] {
                text.append(UInt8(ascii: " "))
                at += 3
            } else {
                text.append(word[at])
                at += 1
            }
        }
    }

    /// Hands over the bytes a `Kind.bytes` word stands for. False when it holds any other character.
    private static func bytes(of word: UnsafeBufferPointer<UInt8>, _ use: (UInt8) -> Void) -> Bool {
        var at = 0
        while at < word.count {
            let length = length(of: word[at])
            guard length <= 2 else { return false }
            let character = length == 1 ? Int(word[at]) : Int(word[at] & 0x1F) << 6 | Int(word[at + 1] & 0x3F)
            guard character < hidden.count, let byte = hidden[character] else { return false }
            use(byte)
            at += length
        }
        return true
    }

    /// The byte a word like `<0x0A>` spells, or nil for every other word.
    private static func byte(spelledBy word: UnsafeBufferPointer<UInt8>) -> UInt8? {
        guard word.count == 6, word[0] == UInt8(ascii: "<"), word[1] == UInt8(ascii: "0"), word[2] == UInt8(ascii: "x"),
            word[5] == UInt8(ascii: ">")
        else { return nil }
        return UInt8(String(decoding: word[3...4], as: UTF8.self), radix: 16)
    }

    /// The visible character each byte is written as: itself where it has one, or the next free one from Ā.
    fileprivate static let visible: [Character] = {
        var free: UInt32 = 0x100
        return (UInt32(0)..<256).map { byte in
            if (0x21...0x7E).contains(byte) || (0xA1...0xAC).contains(byte) || (0xAE...0xFF).contains(byte) {
                return Character(Unicode.Scalar(byte)!)
            }
            defer { free += 1 }
            return Character(Unicode.Scalar(free)!)
        }
    }()

    /// `visible` the other way round.
    private static let hidden: [UInt8?] = {
        var bytes = [UInt8?](repeating: nil, count: 0x144)
        for (byte, character) in visible.enumerated() { bytes[Int(character.unicodeScalars.first!.value)] = UInt8(byte) }
        return bytes
    }()

    /// swift-transformers' `cleanUp(text:)`, step for step.
    private static func tidied(_ text: String) -> String {
        text
            .replacingOccurrences(of: " .", with: ".")
            .replacingOccurrences(of: " ?", with: "?")
            .replacingOccurrences(of: " !", with: "!")
            .replacingOccurrences(of: " ,", with: ",")
            .replacingOccurrences(of: " ' ", with: "'")
            .replacingOccurrences(of: " n't", with: "n't")
            .replacingOccurrences(of: " 'm", with: "'m")
            .replacingOccurrences(of: " 's", with: "'s")
            .replacingOccurrences(of: " 've", with: "'ve")
            .replacingOccurrences(of: " 're", with: "'re")
    }

    // MARK: Words and the chat template

    /// The unknown word's id for a word the model doesn't have, or nil when it has no unknown word.
    func convertTokenToId(_ token: String) -> Int? { tables.id(of: token) ?? unknownID }

    func convertIdToToken(_ id: Int) -> String? { tables.word(id) }

    func applyChatTemplate(
        messages: [[String: any Sendable]], tools: [[String: any Sendable]]?, additionalContext: [String: any Sendable]?
    ) throws -> [Int] {
        var context: [String: Value] = [
            "messages": .array(try messages.map { try Value(any: $0) }), "add_generation_prompt": .boolean(true),
        ]
        if let tools { context["tools"] = .array(try tools.map { try Value(any: $0) }) }
        for (key, value) in additionalContext ?? [:] { context[key] = try Value(any: value) }
        context.merge(templateTokens) { $1 }
        return encode(text: try template.render(context), addSpecialTokens: false)
    }

    // MARK: The files

    /// What tokenizer.json says.
    private struct Words {
        let kind: Kind
        let tables: WordTables
        let byteWords: [Int32]
        let added: [(content: [UInt8], id: Int)]
        let specialIDs: Set<Int>

        init?(file root: JSON.Value) {
            guard let model = yyjson_obj_get(root, "model"), let list = yyjson_obj_get(root, "added_tokens"),
                let vocabulary = yyjson_obj_get(model, "vocab"), let rules = yyjson_obj_get(model, "merges"),
                let kind = Self.kind(of: root, model), let entries = Self.added(in: list),
                let tables = WordTables(vocabulary: vocabulary, rules: rules, added: entries.map(\.word))
            else { return nil }

            var byteWords: [Int32] = []
            for byte in UInt8.min...UInt8.max {
                let word = kind == .bytes ? String(FlatTokenizer.visible[Int(byte)]) : String(format: "<0x%02X>", byte)
                guard let id = tables.id(of: word) else { return nil }
                byteWords.append(Int32(id))
            }
            if kind == .bytes {
                // A word that isn't made of visible bytes couldn't be turned back into text.
                let addedIDs = Set(entries.map(\.word.id))
                for id in 0..<tables.count where !addedIDs.contains(id) {
                    guard tables.withWord(id, { FlatTokenizer.bytes(of: $0) { _ in } }) else { return nil }
                }
            }
            self.kind = kind
            self.tables = tables
            self.byteWords = byteWords
            // Two of the same length can't match at the same place, so only the lengths matter.
            added = entries.map { (Array($0.word.content), $0.word.id) }.sorted { $0.content.count > $1.content.count }
            specialIDs = Set(entries.filter(\.special).map(\.word.id))
        }

        /// Everything the two kinds say in tokenizer.json besides their words, compared whole: nothing here is
        /// read as a setting, so nothing can be read wrongly.
        private static let shapes: [(kind: Kind, json: String)] = [
            (.bytes, #"""
                {"version": "1.0", "truncation": null, "padding": null,
                 "normalizer": {"type": "NFC"},
                 "pre_tokenizer": {"type": "Sequence", "pretokenizers": [
                   {"type": "Split", "pattern": {"Regex": "(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\\r\\n\\p{L}\\p{N}]?[\\p{L}\\p{M}]+|\\p{N}| ?[^\\s\\p{L}\\p{M}\\p{N}]+[\\r\\n]*|\\s*[\\r\\n]+|\\s+(?!\\S)|\\s+"},
                    "behavior": "Isolated", "invert": false},
                   {"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true, "use_regex": false}]},
                 "post_processor": {"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": false, "use_regex": false},
                 "decoder": {"type": "ByteLevel", "add_prefix_space": true, "trim_offsets": true, "use_regex": true},
                 "model": {"type": "BPE", "dropout": null, "unk_token": null, "continuing_subword_prefix": "",
                   "end_of_word_suffix": "", "fuse_unk": false, "byte_fallback": false, "ignore_merges": false}}
                """#),
            (.characters, #"""
                {"version": "1.0", "truncation": null, "padding": null,
                 "normalizer": {"type": "Replace", "pattern": {"String": " "}, "content": "▁"},
                 "pre_tokenizer": {"type": "Split", "pattern": {"String": " "}, "behavior": "MergedWithPrevious", "invert": false},
                 "post_processor": {"type": "TemplateProcessing", "single": [{"Sequence": {"id": "A", "type_id": 0}}],
                   "pair": [{"Sequence": {"id": "A", "type_id": 0}}, {"Sequence": {"id": "B", "type_id": 1}}], "special_tokens": {}},
                 "decoder": {"type": "Sequence", "decoders": [
                   {"type": "Replace", "pattern": {"String": "▁"}, "content": " "}, {"type": "ByteFallback"}, {"type": "Fuse"}]},
                 "model": {"type": "BPE", "dropout": null, "unk_token": "<unk>", "continuing_subword_prefix": null,
                   "end_of_word_suffix": null, "fuse_unk": true, "byte_fallback": true, "ignore_merges": false}}
                """#),
        ]

        private static func kind(of root: JSON.Value, _ model: JSON.Value) -> Kind? {
            shapes.first { shape in
                JSON.read(shape.json) { known in
                    matches(root, known, besides: ["added_tokens", "model"])
                        && matches(model, yyjson_obj_get(known, "model"), besides: ["vocab", "merges"])
                } ?? false
            }?.kind
        }

        /// Whether `object` has the fields named in `besides`, every other one `known` has with the same
        /// value, and nothing else.
        private static func matches(_ object: JSON.Value, _ known: JSON.Value?, besides: [String]) -> Bool {
            guard yyjson_is_obj(object), besides.allSatisfy({ yyjson_obj_get(object, $0) != nil }) else { return false }
            var expected = besides.count, fields = yyjson_obj_iter()
            guard yyjson_obj_iter_init(known, &fields) else { return false }
            while let key = yyjson_obj_iter_next(&fields) {
                guard let name = JSON.string(key) else { return false }
                if besides.contains(name) { continue }
                guard yyjson_equals(yyjson_obj_get(object, name), yyjson_obj_iter_get_val(key)) else { return false }
                expected += 1
            }
            return Int(yyjson_obj_size(object)) == expected
        }

        /// `added_tokens`, or nil when one asks for anything but being matched just as it is.
        private static func added(in list: JSON.Value) -> [(word: WordTables.Added, special: Bool)]? {
            JSON.read(#"{"single_word": false, "lstrip": false, "rstrip": false, "normalized": false}"#) { plain in
                var entries: [(word: WordTables.Added, special: Bool)] = [], tokens = yyjson_arr_iter()
                guard yyjson_arr_iter_init(list, &tokens) else { return nil }
                while let token = yyjson_arr_iter_next(&tokens) {
                    guard matches(token, plain, besides: ["id", "content", "special"]),
                        let content = WordTables.string(yyjson_obj_get(token, "content")), content.allSatisfy({ $0 < 0x80 }),
                        let id = yyjson_obj_get(token, "id"), yyjson_is_uint(id), yyjson_get_uint(id) < 1 << 32,
                        let special = yyjson_obj_get(token, "special"), yyjson_is_bool(special)
                    else { return nil }
                    entries.append((.init(content: content, id: Int(yyjson_get_uint(id))), yyjson_get_bool(special)))
                }
                return Set(entries.map(\.word.id)).count == entries.count ? entries : nil
            }
        }
    }

    /// What tokenizer_config.json and the chat template's own file say.
    private struct Settings {
        let tokenizerClass: String
        /// The special words the chat template can use, by the name it uses.
        let tokens: [String: String]
        let tidiesSpaces: Bool
        let template: String

        init?(folder: URL) {
            guard let settings = JSON.read(folder.appendingPathComponent("tokenizer_config.json"), { Self(file: $0, folder: folder) })
            else { return nil }
            self = settings
        }

        private init?(file root: JSON.Value, folder: URL) {
            guard yyjson_is_obj(root) else { return nil }
            func field(_ name: String) -> JSON.Value? {
                yyjson_obj_get(root, name).flatMap { yyjson_is_null($0) ? nil : $0 }
            }
            // Settings swift-transformers would act on, that no model of ours has.
            guard field("fuse_unk") == nil, field("additional_special_tokens") == nil,
                let tokenizerClass = JSON.string(field("tokenizer_class"))
            else { return nil }
            var tokens: [String: String] = [:]
            for name in ["bos_token", "eos_token", "unk_token", "sep_token", "pad_token", "cls_token", "mask_token"] {
                guard let value = field(name) else { continue }
                guard let token = JSON.string(value) else { return nil }
                tokens[name] = token
            }
            if let value = field("clean_up_tokenization_spaces") {
                guard yyjson_is_bool(value) else { return nil }
                tidiesSpaces = yyjson_get_bool(value)
            } else {
                tidiesSpaces = true  // swift-transformers' choice when the file doesn't say
            }
            let templateFile = folder.appendingPathComponent("chat_template.jinja")
            if FileManager.default.fileExists(atPath: templateFile.path) {
                guard let text = try? String(contentsOf: templateFile, encoding: .utf8) else { return nil }
                template = text
            } else {
                guard !FileManager.default.fileExists(atPath: folder.appendingPathComponent("chat_template.json").path),
                    let text = JSON.string(field("chat_template"))
                else { return nil }
                template = text
            }
            self.tokenizerClass = tokenizerClass
            self.tokens = tokens
        }

        /// The classes our models name. swift-transformers doesn't list Qwen 3.5's: its strict loader
        /// refuses the model for that, and the other one uses the plain joining it uses for all of these.
        func isKnown(strict: Bool) -> Bool {
            tokenizerClass == "GemmaTokenizer" || (tokenizerClass == "Qwen3_5Tokenizer" && !strict)
        }
    }
}

/// Reads JSON for as long as `body` runs. What it hands out points into the file read, so nothing of it
/// may be kept.
private enum JSON {
    typealias Value = UnsafeMutablePointer<yyjson_val>

    /// Strict JSON only. swift-transformers also takes trailing commas and the like: a file with those is its to read.
    static func read<Result>(_ url: URL, _ body: (Value) -> Result?) -> Result? {
        let file = open(url.path, O_RDONLY)
        guard file >= 0 else { return nil }
        defer { close(file) }
        var facts = stat()
        guard fstat(file, &facts) == 0, facts.st_size > 0 else { return nil }
        let size = Int(facts.st_size)
        // One block straight from the system for the file and everything parsed from it, and straight back
        // after. Freed the usual way, the 50 to 80 MB would stay counted as Iris's for good. Only the part
        // that's used takes up memory; the parser asks for room for the worst file of this size.
        let text = (size + Int(YYJSON_PADDING_SIZE) + 15) & ~15
        let room = yyjson_read_max_memory_usage(size, YYJSON_READ_INSITU)
        guard let block = mmap(nil, text + room, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0), block != MAP_FAILED
        else { return nil }
        defer { munmap(block, text + room) }
        var done = 0
        while done < size {
            let count = Darwin.read(file, block + done, size - done)
            if count < 0, errno == EINTR { continue }
            guard count > 0 else { return nil }
            done += count
        }
        var allocator = yyjson_alc()
        guard yyjson_alc_pool_init(&allocator, block + text, room),
            let document = yyjson_read_opts(block.assumingMemoryBound(to: CChar.self), size, YYJSON_READ_INSITU, &allocator, nil)
        else { return nil }
        return yyjson_doc_get_root(document).flatMap(body)
    }

    static func read<Result>(_ text: String, _ body: (Value) -> Result?) -> Result? {
        guard let document = yyjson_read(text, text.utf8.count, 0) else { return nil }
        defer { yyjson_doc_free(document) }
        return yyjson_doc_get_root(document).flatMap(body)
    }

    static func string(_ value: Value?) -> String? {
        WordTables.string(value).map { String(decoding: $0, as: UTF8.self) }
    }
}
