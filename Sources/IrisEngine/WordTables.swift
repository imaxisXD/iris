import Foundation
import yyjson

/// A model's words and the rules for joining them, as a handful of flat arrays.
///
/// tokenizer.json lists about 250,000 words and up to 515,000 joining rules. swift-transformers turns
/// each into objects of its own (a string, a dictionary entry, a pair of strings), which was four fifths
/// of every model load. Here a word is a run of bytes in one array and a rule is one number, so building
/// them takes a tenth of the time and nothing is left behind to clean up.
///
/// Words are compared byte for byte, as the tokenizer the models were trained with does. Anything in the
/// file that doesn't add up makes `init` return nil, and the caller loads it the library's way.
struct WordTables: Sendable {
    /// How many words there are. Their ids are 0 up to this, with none left out.
    let count: Int

    /// Every word's UTF-8, one after another in id order.
    private var text: [UInt8]
    /// Where each word starts in `text`, and where the last one ends.
    private var starts: [UInt32]
    /// Word to id, open addressing: the low 20 bits are id + 1 (0 is an empty slot), the high 12 are bits
    /// of the word's hash, so most words that aren't the one looked for are passed by without reading them.
    private var wordSlots: [UInt32]
    /// Two ids side by side to the rule that joins them, open addressing: left id (20 bits), right id (20)
    /// and the rule's place in the list + 1 (24). 0 is an empty slot.
    private var ruleSlots: [UInt64]
    /// The word each rule makes, by its place in the list.
    private var joined: [UInt32]

    private static let maximumWords = 1 << 20 - 1
    private static let maximumRules = 1 << 24 - 1

    /// An entry of `added_tokens`: a word matched whole, before the text is split up.
    struct Added { let content: UnsafeBufferPointer<UInt8>, id: Int }

    init?(vocabulary: UnsafeMutablePointer<yyjson_val>, rules: UnsafeMutablePointer<yyjson_val>, added: [Added]) {
        guard yyjson_is_obj(vocabulary), yyjson_is_arr(rules) else { return nil }
        let listed = Int(yyjson_obj_size(vocabulary)), ruleCount = Int(yyjson_arr_size(rules))
        guard listed > 0, listed + added.count < Self.maximumWords, ruleCount < Self.maximumRules else { return nil }

        // Every word under its id, each id once.
        var words = [UnsafeBufferPointer<UInt8>?](repeating: nil, count: listed + added.count)
        var seen = 0
        var entries = yyjson_obj_iter()
        guard yyjson_obj_iter_init(vocabulary, &entries) else { return nil }
        while let key = yyjson_obj_iter_next(&entries) {
            guard let word = Self.string(key), let value = yyjson_obj_iter_get_val(key), yyjson_is_uint(value),
                let id = Int(exactly: yyjson_get_uint(value)), id < words.count, words[id] == nil
            else { return nil }
            words[id] = word
            seen += 1
        }
        guard seen == listed else { return nil }
        for token in added {
            guard token.id >= 0, token.id < words.count else { return nil }
            if let known = words[token.id] {
                guard Self.same(known, token.content) else { return nil }
            } else {
                words[token.id] = token.content
                seen += 1
            }
        }
        // No gaps: the ids in use are exactly 0..<seen.
        guard words[..<seen].allSatisfy({ $0 != nil }) else { return nil }
        count = seen

        let bytes = words[..<seen].reduce(0) { $0 + $1!.count }
        guard bytes < Int(UInt32.max) else { return nil }
        text = []
        text.reserveCapacity(bytes)
        starts = []
        starts.reserveCapacity(seen + 1)
        wordSlots = [UInt32](repeating: 0, count: Self.slots(for: seen))
        ruleSlots = [UInt64](repeating: 0, count: Self.slots(for: ruleCount))
        joined = []
        joined.reserveCapacity(ruleCount)

        var longest = 0
        for word in words[..<seen] {
            starts.append(UInt32(text.count))
            text.append(contentsOf: word!)
            longest = max(longest, word!.count)
        }
        starts.append(UInt32(text.count))
        for id in 0..<seen where !insertWord(id) { return nil }

        // Each rule joins two words into a third. All three have to be words themselves: then joining
        // needs only ids, and a rule about anything else could never have applied.
        var pair = [UInt8](repeating: 0, count: longest)
        var list = yyjson_arr_iter()
        guard yyjson_arr_iter_init(rules, &list) else { return nil }
        while let rule = yyjson_arr_iter_next(&list) {
            guard yyjson_is_arr(rule), yyjson_arr_size(rule) == 2,
                let left = Self.string(yyjson_arr_get(rule, 0)), let right = Self.string(yyjson_arr_get(rule, 1)),
                left.count + right.count <= longest,
                let leftID = id(of: left), let rightID = id(of: right)
            else { return nil }
            let whole: Int? = pair.withUnsafeMutableBufferPointer { buffer in
                memcpy(buffer.baseAddress!, left.baseAddress!, left.count)
                memcpy(buffer.baseAddress! + left.count, right.baseAddress!, right.count)
                return id(of: UnsafeBufferPointer(rebasing: buffer[..<(left.count + right.count)]))
            }
            guard let whole, insertRule(left: leftID, right: rightID) else { return nil }
            joined.append(UInt32(whole))
        }
        guard joined.count == ruleCount else { return nil }
    }

    // MARK: Words

    /// The id of a word, or nil when the model has no such word.
    func id(of word: UnsafeBufferPointer<UInt8>) -> Int? {
        guard !word.isEmpty else { return nil }
        let hash = Self.hash(word)
        let tag = UInt32(truncatingIfNeeded: hash >> 52) << 20
        let mask = wordSlots.count - 1
        var slot = Int(truncatingIfNeeded: hash) & mask
        while true {
            let entry = wordSlots[slot]
            if entry == 0 { return nil }
            if entry & 0xFFF0_0000 == tag {
                let id = Int(entry & 0xF_FFFF) - 1
                let start = Int(starts[id])
                if Int(starts[id + 1]) - start == word.count,
                    text.withUnsafeBufferPointer({ memcmp($0.baseAddress! + start, word.baseAddress!, word.count) == 0 }) {
                    return id
                }
            }
            slot = (slot + 1) & mask
        }
    }

    func id(of word: String) -> Int? {
        var word = word
        return word.withUTF8 { id(of: $0) }
    }

    /// Reads a word's bytes. `id` must be one of `0..<count`.
    func withWord<Result>(_ id: Int, _ body: (UnsafeBufferPointer<UInt8>) -> Result) -> Result {
        let start = Int(starts[id]), end = Int(starts[id + 1])
        return text.withUnsafeBufferPointer { body(UnsafeBufferPointer(rebasing: $0[start..<end])) }
    }

    func word(_ id: Int) -> String? {
        guard id >= 0, id < count else { return nil }
        return withWord(id) { String(decoding: $0, as: UTF8.self) }
    }

    // MARK: Joining

    /// The rule that joins two words side by side: its place in the list (the lowest goes first) and the
    /// word it makes.
    @inline(__always)
    func rule(_ left: Int32, _ right: Int32) -> (place: UInt64, makes: Int32)? {
        guard left >= 0, right >= 0 else { return nil }
        let pair = UInt64(left) << 20 | UInt64(right)
        let mask = ruleSlots.count - 1
        var slot = Self.ruleHash(pair) & mask
        while true {
            let entry = ruleSlots[slot]
            if entry == 0 { return nil }
            if entry >> 24 == pair {
                let place = entry & 0xFF_FFFF - 1
                return (place, Int32(joined[Int(place)]))
            }
            slot = (slot + 1) & mask
        }
    }

    /// Joins the words of one piece of text for as long as a rule applies, the lowest rule first and the
    /// leftmost of two equal ones. Each symbol is a word's id, or a negative number for something that
    /// isn't a word, which nothing joins to and which comes back as it was.
    ///
    /// The same steps as swift-transformers' `BPETokenizer.bpe(token:)` and Hugging Face's tokenizers:
    /// neighbours in a linked list, and the rules that could apply in a heap. An entry whose words have
    /// changed since is noticed when it comes up, and passed over.
    struct Joiner {
        private let tables: WordTables
        private var next: [Int32] = []
        private var previous: [Int32] = []
        /// Rule's place (the high 32 bits) and the left symbol's position: the order they're tried in.
        private var waiting: [UInt64] = []

        init(_ tables: WordTables) { self.tables = tables }

        mutating func join(_ symbols: inout [Int32]) {
            let count = symbols.count
            guard count > 1 else { return }
            next.removeAll(keepingCapacity: true)
            previous.removeAll(keepingCapacity: true)
            waiting.removeAll(keepingCapacity: true)
            for position in 0..<count {
                next.append(position + 1 == count ? Self.end : Int32(position + 1))
                previous.append(Int32(position) - 1)
            }
            for position in 0..<(count - 1) { offer(position, symbols) }
            while let first = pop() {
                let left = Int(first & 0xFFFF_FFFF)
                guard next[left] >= 0 else { continue }
                let right = Int(next[left])
                guard let rule = tables.rule(symbols[left], symbols[right]), rule.place == first >> 32 else { continue }
                symbols[left] = rule.makes
                next[left] = next[right]
                if next[right] >= 0 { previous[Int(next[right])] = Int32(left) }
                next[right] = Self.absorbed
                if previous[left] >= 0 { offer(Int(previous[left]), symbols) }
                offer(left, symbols)
            }
            // The first symbol is never absorbed: words only ever join onto the one to their left.
            var kept = 0
            for position in 0..<count where next[position] != Self.absorbed {
                symbols[kept] = symbols[position]
                kept += 1
            }
            symbols.removeSubrange(kept...)
        }

        private static let end: Int32 = -1
        private static let absorbed: Int32 = -2

        private mutating func offer(_ left: Int, _ symbols: [Int32]) {
            guard next[left] >= 0, let rule = tables.rule(symbols[left], symbols[Int(next[left])]) else { return }
            waiting.append(rule.place << 32 | UInt64(left))
            var child = waiting.count - 1
            while child > 0 {
                let parent = (child - 1) / 2
                if waiting[parent] <= waiting[child] { break }
                waiting.swapAt(parent, child)
                child = parent
            }
        }

        private mutating func pop() -> UInt64? {
            guard let first = waiting.first else { return nil }
            let last = waiting.removeLast()
            if waiting.isEmpty { return first }
            waiting[0] = last
            var parent = 0
            while true {
                var smallest = parent
                for child in (2 * parent + 1)...(2 * parent + 2)
                where child < waiting.count && waiting[child] < waiting[smallest] { smallest = child }
                if smallest == parent { return first }
                waiting.swapAt(parent, smallest)
                parent = smallest
            }
        }
    }

    // MARK: Building

    /// A power of two with at least half the slots left empty.
    private static func slots(for count: Int) -> Int {
        var slots = 1024
        while slots < count * 2 { slots *= 2 }
        return slots
    }

    /// Puts word `id` in the table. False when the same word is there under another id.
    private mutating func insertWord(_ id: Int) -> Bool {
        let hash: UInt64 = withWord(id) { Self.hash($0) }
        guard withWord(id, { self.id(of: $0) }) == nil else { return false }
        let mask = wordSlots.count - 1
        var slot = Int(truncatingIfNeeded: hash) & mask
        while wordSlots[slot] != 0 { slot = (slot + 1) & mask }
        wordSlots[slot] = UInt32(truncatingIfNeeded: hash >> 52) << 20 | UInt32(id + 1)
        return true
    }

    /// Puts the next rule in the table. False when these two words already have one.
    private mutating func insertRule(left: Int, right: Int) -> Bool {
        let pair = UInt64(left) << 20 | UInt64(right)
        let mask = ruleSlots.count - 1
        var slot = Self.ruleHash(pair) & mask
        while ruleSlots[slot] != 0 {
            if ruleSlots[slot] >> 24 == pair { return false }
            slot = (slot + 1) & mask
        }
        ruleSlots[slot] = pair << 24 | UInt64(joined.count + 1)
        return true
    }

    @inline(__always)
    private static func ruleHash(_ pair: UInt64) -> Int {
        Int(truncatingIfNeeded: (pair &* 0x9E37_79B9_7F4A_7C15) >> 32)
    }

    private static func hash(_ word: UnsafeBufferPointer<UInt8>) -> UInt64 {
        let bytes = UnsafeRawBufferPointer(word)
        var hash = 0x9E37_79B9_7F4A_7C15 ^ UInt64(bytes.count)
        var at = 0
        while bytes.count - at >= 8 {
            hash = (hash ^ bytes.loadUnaligned(fromByteOffset: at, as: UInt64.self)) &* 0xFF51_AFD7_ED55_8CCD
            hash ^= hash >> 32
            at += 8
        }
        var rest: UInt64 = 0
        while at < bytes.count {
            rest = rest << 8 | UInt64(bytes[at])
            at += 1
        }
        hash = (hash ^ rest) &* 0xC4CE_B9FE_1A85_EC53
        return hash ^ (hash >> 29)
    }

    private static func same(_ one: UnsafeBufferPointer<UInt8>, _ other: UnsafeBufferPointer<UInt8>) -> Bool {
        one.count == other.count && memcmp(one.baseAddress!, other.baseAddress!, one.count) == 0
    }

    /// A JSON string's bytes, or nil for anything else and for an empty one.
    static func string(_ value: UnsafeMutablePointer<yyjson_val>?) -> UnsafeBufferPointer<UInt8>? {
        guard let value, let start = yyjson_get_str(value), yyjson_get_len(value) > 0 else { return nil }
        return UnsafeBufferPointer(
            start: UnsafeRawPointer(start).assumingMemoryBound(to: UInt8.self), count: yyjson_get_len(value))
    }
}
