import Foundation

/// Finds code pasted into a message without backticks round it, so Fix and the tones leave it
/// exactly as it is: to a grammar model `let i = 0` is a sentence with a small i.
///
/// Whole lines only, and careful the other way too: a line wrongly taken for code is a line
/// whose mistakes are never fixed, so a line needs several signs of code at once ("Total = 40",
/// "Date: Monday" and "Mon -> Tue" have one each), and words that hold sentences together
/// ("the", "we", "is") count against it.
public enum CodeSpotter {
    /// The code in `text`, in order: each range runs from the start of its first line to the end
    /// of its last, without the line break after it.
    public static func ranges(in text: String) -> [Range<String.Index>] {
        let lines = split(text)
        let looks = lines.map { look(at: $0.text) }
        var out: [Range<String.Index>] = []
        var next = 0
        while next < lines.count {
            guard let seed = looks[next...].firstIndex(where: { $0.score >= strong }) else { break }
            var first = seed, last = seed
            // Up to the lines just above that belong with it: a comment, the middle of a call.
            while first > next, looks[first - 1].joins { first -= 1 }
            // Down through code, and over a short gap when code goes on after it.
            var probe = seed + 1, gap = 0
            while probe < lines.count {
                let line = looks[probe]
                if line.score >= strong || (gap == 0 && line.joins) {
                    last = probe
                    gap = 0
                    // A comment or a docstring opened here is the program's until it closes.
                    if let close = closing(of: lines[probe].text, after: probe, in: lines) {
                        last = close
                        probe = close
                    }
                } else if line.isBlank || line.joins {
                    gap += 1
                } else if line.isIndented, !line.isSentence, gap < 2 {
                    gap += 1
                } else {
                    break
                }
                if gap > 3 { break }
                probe += 1
            }
            let block = looks[first...last]
            if block.reduce(0, { $0 + max(0, $1.score) }) >= enough {
                out.append(lines[first].range.lowerBound ..< lines[last].range.upperBound)
            }
            next = last + 1
        }
        if out.isEmpty, let settings = settingsFile(lines, looks) { return [settings] }
        return out
    }

    /// A line with this much is code by itself.
    static let strong = 3
    /// A block needs this much in all: one strong line alone has to be plainer than that.
    static let enough = 4

    struct Look {
        var score = 0
        var isBlank = false
        var isComment = false
        var isIndented = false
        /// Reads as words for a person, not code.
        var isSentence = false
        /// Goes with code beside it, though it couldn't be told alone.
        var joins: Bool { !isBlank && !isSentence && (score > 0 || isComment) }
    }

    /// Words that hold sentences together and hardly ever stand bare in code.
    private static let glue: Set<String> = [
        "the", "a", "an", "is", "are", "was", "were", "be", "been", "to", "of", "and", "or", "we", "you", "i", "he",
        "she", "they", "it", "its", "my", "your", "our", "their", "me", "us", "them", "this", "that", "these", "those",
        "have", "has", "had", "will", "would", "can", "could", "should", "not", "but", "so", "if", "on", "at", "by",
        "with", "about", "when", "what", "how", "there", "please", "just", "also", "very",
    ]

    /// Each is looked for at the start of the line only.
    static let shapes: [(NSRegularExpression, Int)] = [
        // let x =, const x =, var x:, auto x =, val x =
        (#"^(?:export\s+|pub\s+|private\s+|public\s+|static\s+|final\s+|@\w+\s+)*(?:let|var|const|val|auto)\s+(?:mut\s+)?[\[{(]?[\w$]+.*[=:]"#, 4),
        // fn x(, func x(, def x(, function x(
        (#"^(?:[\w@()]+\s+)*(?:fn|func|def|function)\s+[\w$.]+\s*[(<\[]|^def\s+[\w.]+[?!=]?$"#, 4),
        // items.each do |item|, attr_reader :name
        (#"^.*\bdo\s*\|[^|]*\|$|^(?:attr_\w+|has_many|belongs_to|validates|private_constant)\s+:\w"#, 4),
        // class X {, struct X:, enum X {
        (#"^(?:[\w@]+\s+)*(?:class|struct|enum|interface|protocol|extension|impl|trait|namespace|module)\s+[\w.<>:,& ]+(?:\([\w., ]*\))?\s*[{:]\s*$"#, 4),
        (#"^(?:import|from)\s+[\w.@/{}*, '"-]+(?:\s+(?:import|from|as)\s+[\w.{}*, @/'"-]+);?$"#, 4),
        (#"^import\s+[\w.@/]+;?$|^import\s+['"]|^use\s+[\w:]+::|^using\s+[\w.]+;|^package\s+[\w.]+;|^#\s*(?:include|define|ifdef|ifndef|endif|pragma|import)\b|^#!\s*/|^require\s*\(?['"]"#, 4),
        // if (x) {, for x in y {, while cond:, } else {
        (#"^\}?\s*(?:if|else if|elif|for|while|switch|match|guard|catch|do|try|else|with|unless|foreach)\b.*(?:\{|\bthen|\bdo)$"#, 4),
        (#"^(?:if|elif|for|while|with|except)\b[^,]*[\w)\]'"]\s*:$"#, 2),
        (#"^(?:if|unless|while|until|elsif|when|rescue)\s+[!@:]?[\w.]*[._?@:(][\w.?!()\[\]:&| =<>'"-]*$"#, 2),
        (#"^(?:else|try|finally|default|do|then|fi|done|esac|end|endif|begin|pass|break|continue|return)\s*[:;]?$"#, 2),
        (#"^(?:return|throw|yield|await|raise|case|print|echo|export|local|set|unset|source|exit|assert)\b.*[;:)}\]"$]$"#, 2),
        // "name": value, 'name': value
        (#"^["'][\w$ @./-]+["']\s*:\s*(?:["'\[{\d-]|true|false|null)"#, 4),
        (#"^["'][^"']*["'],?$"#, 1),
        // color: red;  --ink: #111;
        (#"^-{0,2}[a-z][\w-]*\s*:\s*[^;]+;(?:\s*(?:/\*.*\*/|//.*))?$"#, 3),
        // a { color: red; }  { path = "x" },
        (#"^[^{}]*\{\s*[\w-]+\s*[:=][^{}]*\},?$"#, 4),
        // name = "value", retries = 3
        (#"^[\w.-]+\s*=\s*(?:["'\[{]|-?\d|true\b|false\b)"#, 3),
        // x = 1, x.y += 2, NAME="$1", x: Int = 3
        (#"^(?:(?:\w+\s+)?[*&]*)?[\w$.\[\]>()*-]+(?:\s*:\s*[\w<>\[\]., &?|'"]+)?\s*(?:[:+*/|&^%-]|<<|>>|\?\?|\|\|)?=(?!=)\s*\S"#, 2),
        (#"^[A-Z_][A-Z0-9_]*=\S*"#, 3),
        // <div class="x">, </div>, <br/>
        (#"^</?[a-zA-Z][\w:.-]*(?:\s+[\w:@.-]+(?:=(?:"[^"]*"|'[^']*'|\{.*|\S+))?)*\s*/?>?"#, 3),
        (#"^[\w:@.-]+=(?:"[^"]*"|\{.*\})\s*/?>?$"#, 3),
        (#"^(?:SELECT|INSERT INTO|UPDATE|DELETE FROM|CREATE|ALTER|DROP|FROM|WHERE|(?:LEFT |INNER |RIGHT )?JOIN|GROUP BY|ORDER BY|VALUES|SET|LIMIT|BEGIN|COMMIT|REFERENCES|PRIMARY KEY|FOREIGN KEY)\b(?:.*[*(),;=]|\s+[\w."]+$)"#, 3),
        (#"^select\s.+\sfrom\s+[\w."]"#, 3),
        (#"^\w+\s+(?:INTEGER|TEXT|VARCHAR|BIGINT|BOOLEAN|TIMESTAMP|REAL|BLOB|NUMERIC|SERIAL|UUID|INT)\b"#, 3),
        (#"^[`"\w]+\s+(?i:integer|text|varchar|bigint|boolean|timestamp|real|blob|numeric|uuid|int)\b.*\b(?i:not null|primary key|default|references|unique)\b"#, 4),
        (#"^`\w+`\s+\w+(?:\(\d+\))?,?$"#, 3),
        // module Gem::Deprecate, class Reader < Base
        (#"^(?:module|class)\s+[A-Z]\w*(?:(?:::\w+)+|\s*<\s*[A-Z][\w:]*)$"#, 4),
        (#"^(?:echo|test|if|find|env|exec|read|vim)\s.*(?:"\$|\$\{|\$\(|\$[@#?*\d])"#, 2),
        (#"^(?:self|cls|this|@\w+)\.?\w*(?:\.\w+)*\s*[=.(]"#, 3),
        // $ npm install, sudo x, git x --flag
        (#"^\$\s+[a-z./~]"#, 4),
        (#"^(?:sudo|npm|npx|pnpm|yarn|git|docker|kubectl|curl|brew|pip3?|cargo|chmod|mkdir|cd|ls|rm|cp|mv|ssh|scp|tar|sed|awk|grep|apt(?:-get)?)\s+(?:\S+\s+)*(?:-{1,2}\w|[./~]\S*/|\S+/\S+\.\w|\|)"#, 4),
        (#"^\[{1,2}[\w."' -]+\]{1,2}$"#, 2),
        // @Override, #[derive(Debug)], @media (x) {
        (#"^#!?\[.*\]$|^@[\w.]+\(.*\)$|^@(?:media|import|property|keyframes|supports)\b"#, 4),
        (#"^[.#]?[\w-]+(?:[\s>+~,:.#]+[\w-]+)*\s*\{$"#, 3),
    ].compactMap { pattern, weight in (try? NSRegularExpression(pattern: pattern)).map { ($0, weight) } }

    /// Joins that no sentence has, however it's typed.
    private static let marks = ["==", "!=", "&&", "||", "+=", "-=", "::", "</", "/>", "${", "$(", "();", "()", ":=", "<<", "?.", "});", "[]", "{}"]
    /// Joins people use as arrows too.
    private static let arrows = ["->", "=>", "<-", ">=", "<="]

    static func look(at line: Substring) -> Look {
        var found = Look()
        let indent = line.prefix { $0 == " " || $0 == "\t" }
        let body = trimmed(line)
        guard let first = body.utf8.first, let last = body.utf8.last else {
            found.isBlank = true
            return found
        }
        found.isIndented = indent.contains("\t") || indent.count >= 2
        for opener in ["//", "/*", "*/", "<!--", "--[", "///", "# ", "## ", "### ", "#### ", "##### ", "#:", "* ", "-- ", "\"\"\""] where body.hasPrefix(opener) {
            found.isComment = true
        }
        // A comment is code's company, never the proof of it: "# Notes" and "* milk" are lists.
        let (bare, hasComment) = withoutQuotesOrComment(body)
        let words = plainWords(bare)
        let glued = words.reduce(0) { $0 + (glue.contains($1) ? 1 : 0) }

        if found.isComment, first == 0x2F || first == 0x3C { found.score += 1 }
        if !found.isComment {
            // Only brackets and their commas: "}", "});", "],". Not ";)", which is a wink.
            if body.utf8.allSatisfy({ "{}[]();,<>/".utf8.contains($0) }) {
                if body != ";)", body != ")", body != "/", body != ";", body != "<3" { found.score += 3 }
            } else {
                let short = shortRuns(body)
                let range = NSRange(short.startIndex..., in: short)
                var shaped = 0, rounds = patience
                for (shape, weight) in shapes where weight > shaped {
                    if has(shape, in: short, range: range, rounds: &rounds) { shaped = weight }
                }
                let called = calls(in: bare)
                found.score = shaped
                let joined = marks.reduce(0) { $0 + (bare.contains($1) ? 1 : 0) }
                found.score += min(joined, 2) * 2
                if arrows.contains(where: { bare.contains($0) }) { found.score += 1 }
                found.score += min(called, 2)
                if names(in: bare) { found.score += 1 }
                switch last {
                case 0x7B: found.score += 2  // {
                case 0x3B: found.score += called > 0 || bare.contains(" = ") ? 3 : body.contains("&") ? 0 : 1  // ; but not &gt;
                case 0x3A: found.score += body.hasSuffix("):") ? 2 : 0  // :
                case 0x28, 0x5B: found.score += 2  // ( [
                case 0x7D, 0x5D: found.score += 1  // } ]
                case 0x2C, 0x29: found.score += found.score > 0 || found.isIndented ? 1 : 0  // , )
                case 0x5C: found.score += 2  // \ at the end of a shell line
                default: break
                }
                if first == 0x7D || first == 0x2E && body.utf8.dropFirst().first.map(isLetter) == true { found.score += 2 }  // } or .method
                if hasComment, found.score > 0 { found.score += 1 }
                // Names like get() turn up in sentences about code: many plain words, no code shape.
                if shaped < 4, words.count > 3 { found.score -= (words.count - 2) / 2 }
            }
        }
        // Sentences: glue words count against it, more so in a line that ends like one.
        if glued > 0 {
            let ends = last == 0x2E || last == 0x3F || last == 0x21
            found.score -= glued * (ends ? 2 : 1)
        }
        found.isSentence = !found.isComment && found.score < strong
            && (words.count >= 4 && glued >= 1 || words.count >= 6 || glued >= 2)
        if found.isComment { found.score = min(found.score, 1) }
        found.score = max(found.score, 0)
        return found
    }

    /// `s` with every run of more than 8 of one character cut to 8. Several shapes have parts next
    /// to each other that can all take the same characters, so their time grows with the cube of a
    /// run: "Total:", 800 spaces and a price took 14 seconds. No shape can count past 5 of one
    /// character, so none can tell; keep it so when adding one.
    static func shortRuns(_ s: String) -> String {
        var last: Unicode.Scalar?, run = 0
        func isExtra(_ c: Unicode.Scalar) -> Bool {
            run = c == last ? run + 1 : 1
            last = c
            return run > 8
        }
        guard s.unicodeScalars.contains(where: isExtra) else { return s }
        last = nil
        return String(s.unicodeScalars.filter { !isExtra($0) })
    }

    /// How long the shapes may take over one line in all, in rounds of 10,000 steps. The regex
    /// engine counts them, so it's the same on every computer. Real code in one line of 6,000
    /// characters takes 3; the worst line takes about 40 ms to use up 40.
    static let patience = 40

    /// Whether `line` has `shape`, using up `rounds`. Once they're gone the answer is no: a search
    /// that long is trying every way to share out a line that doesn't fit. A short line can't take
    /// long. Anchored, or a round is reported for every place the search starts from too.
    static func has(_ shape: NSRegularExpression, in line: String, range: NSRange, rounds: inout Int) -> Bool {
        if range.length <= 100 { return shape.firstMatch(in: line, options: .anchored, range: range) != nil }
        guard rounds > 0 else { return false }
        var found = false, left = rounds
        shape.enumerateMatches(in: line, options: [.anchored, .reportProgress], range: range) { match, _, stop in
            if match != nil { found = true } else { left -= 1 }
            if found || left <= 0 { stop.pointee = true }
        }
        rounds = left
        return found
    }

    /// Settings written one to a line (YAML), which no line shows alone: "name: build". Taken as
    /// code only when most of the text is that, nested, with small plain keys: "Date: Monday" and
    /// "agenda:" above a list stay a message.
    private static func settingsFile(_ lines: [Line], _ looks: [Look]) -> Range<String.Index>? {
        guard let key = settingsKey else { return nil }
        var keys = 0, nested = 0, others = 0, first: Int?, last = 0
        for (index, line) in lines.enumerated() where !looks[index].isBlank && !looks[index].isComment {
            let body = String(line.text)
            if key.firstMatch(in: body, range: NSRange(body.startIndex..., in: body)) != nil {
                keys += 1
                if looks[index].isIndented { nested += 1 }
            } else if looks[index].isIndented {
                others += 1
            } else {
                return nil
            }
            if first == nil { first = index }
            last = index
        }
        guard let first, keys >= 3, nested >= 2, others <= keys / 2 else { return nil }
        return lines[first].range.lowerBound ..< lines[last].range.upperBound
    }

    private static let settingsKey = try? NSRegularExpression(
        pattern: #"^\s*(?:- )?(?:[a-z_][\w./-]*|"[^"]+"):(?:\s+\S.*)?$|^\s+- [\w./@:"'$-]+$"#)

    // MARK: - Pieces

    /// The line that closes a `"""` or `/*` left open on this one.
    private static func closing(of line: Substring, after index: Int, in lines: [Line]) -> Int? {
        let quotes = line.components(separatedBy: "\"\"\"").count - 1
        let end: String
        if quotes % 2 == 1 {
            end = "\"\"\""
        } else if let open = line.range(of: "/*", options: .backwards), line[open.upperBound...].range(of: "*/") == nil {
            end = "*/"
        } else {
            return nil
        }
        return lines[(index + 1)...].firstIndex { $0.text.contains(end) }
    }

    struct Line {
        let text: Substring
        let range: Range<String.Index>
    }

    private static func split(_ text: String) -> [Line] {
        var out: [Line] = []
        var start = text.startIndex
        while true {
            let end = text[start...].firstIndex(where: \.isNewline) ?? text.endIndex
            out.append(Line(text: text[start..<end], range: start..<end))
            guard end < text.endIndex else { return out }
            start = text.index(after: end)
        }
    }

    private static func trimmed(_ line: Substring) -> String {
        FixGuard.fastTrimWhitespace(String(line))
    }

    private static func isLetter(_ b: UInt8) -> Bool { (b | 0x20) >= 0x61 && (b | 0x20) <= 0x7A }
    private static func isWord(_ b: UInt8) -> Bool { isLetter(b) || (b >= 0x30 && b <= 0x39) || b == 0x5F || b >= 0x80 }

    /// The line without what's in its quotes or after its `//`: words there are the program's
    /// messages and notes, not the writer's sentence. An apostrophe inside a word isn't a quote.
    private static func withoutQuotesOrComment(_ s: String) -> (bare: String, comment: Bool) {
        var out: [UInt8] = []
        let bytes = Array(s.utf8)
        out.reserveCapacity(bytes.count)
        var i = 0
        while i < bytes.count {
            let b = bytes[i]
            if b == 0x22 || b == 0x27 {
                let apostrophe = b == 0x27 && i > 0 && isWord(bytes[i - 1])
                if !apostrophe, let close = bytes[(i + 1)...].firstIndex(of: b) {
                    out.append(b); out.append(b)
                    i = close + 1
                    continue
                }
            }
            if b == 0x2F, i + 1 < bytes.count, bytes[i + 1] == 0x2F, i > 0, bytes[i - 1] == 0x20 {
                return (String(decoding: out, as: UTF8.self), true)
            }
            out.append(b)
            i += 1
        }
        return (String(decoding: out, as: UTF8.self), false)
    }

    /// Words with spaces round them, lowercased: not `user.name`, `to_string` or `get(`.
    private static func plainWords(_ s: String) -> [String] {
        s.split(whereSeparator: { $0 == " " || $0 == "\t" }).compactMap { piece in
            let word = piece.trimmingCharacters(in: CharacterSet(charactersIn: ".,!?;:\"“”()"))
            guard !word.isEmpty, word.utf8.allSatisfy({ isLetter($0) || $0 == 0x27 || $0 == 0x2D || $0 >= 0x80 }) else { return nil }
            return word.lowercased()
        }
    }

    /// Names called with their brackets on: `open(path`, not "file(s)" or "call me (later)".
    private static func calls(in s: String) -> Int {
        let bytes = Array(s.utf8)
        var count = 0
        for i in bytes.indices.dropFirst() where bytes[i] == 0x28 && isWord(bytes[i - 1]) {
            let rest = bytes[(i + 1)...].prefix(3)
            if rest.elementsEqual("s)".utf8) || rest.starts(with: "s)".utf8) || rest.starts(with: "es)".utf8) { continue }
            count += 1
        }
        return count
    }

    /// A name only code has: snake_case, camelCase, a.b(.
    private static func names(in s: String) -> Bool {
        let bytes = Array(s.utf8)
        for i in bytes.indices.dropFirst().dropLast() {
            let a = bytes[i - 1], b = bytes[i], c = bytes[i + 1]
            if b == 0x5F, isWord(a), isWord(c) { return true }
            if a >= 0x61, a <= 0x7A, b >= 0x41, b <= 0x5A, c >= 0x61, c <= 0x7A { return true }
        }
        return false
    }
}
