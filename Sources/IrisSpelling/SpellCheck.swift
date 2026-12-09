import AppKit
import Foundation

/// Dictionary membership check for `LanguageCheck.looksNonEnglish`.
///
/// Thread-safe and off-MainActor: common English words hit an in-process set in <1µs,
/// subsequent lookups hit a bounded cache, and only genuine misses invoke `NSSpellChecker`
/// over XPC (serialized behind a lock).
public enum SpellCheck {
    private static let lock = NSLock()
    private static let cacheLimit = 8192
    private nonisolated(unsafe) static var cache: [String: Bool] = [:]

    /// High-frequency US + UK English words checked in RAM before touching `AppleSpell` XPC.
    private static let commonEnglish: Set<String> = [
        "a", "about", "above", "across", "actually", "add", "after", "again", "against", "age",
        "ago", "agree", "ahead", "all", "allow", "almost", "alone", "along", "already", "also",
        "although", "always", "am", "among", "amount", "an", "analyse", "analyze", "and", "another",
        "answer", "any", "anyone", "anything", "anyway", "apologise", "apologize", "app", "appear",
        "apply", "appreciate", "approach", "are", "area", "aren't", "around", "arrive", "as", "ask",
        "asked", "asking", "at", "attach", "attached", "available", "avoid", "away", "back", "bad",
        "based", "basic", "be", "because", "become", "been", "before", "begin", "behaviour", "behavior",
        "behind", "being", "believe", "below", "best", "better", "between", "big", "bit", "block",
        "both", "bring", "bug", "build", "business", "busy", "but", "buy", "by", "call", "called",
        "calling", "came", "can", "can't", "cancel", "cannot", "care", "case", "catch", "cause",
        "centre", "center", "certain", "chance", "change", "changed", "changes", "check", "checked",
        "checking", "choice", "choose", "city", "clean", "clear", "clearly", "click", "client",
        "close", "closed", "code", "colour", "color", "colours", "colors", "come", "comes", "coming",
        "comment", "common", "company", "compare", "complete", "completed", "confirm", "consider",
        "contact", "content", "continue", "control", "copy", "correct", "cost", "could", "couldn't",
        "count", "country", "couple", "course", "cover", "create", "created", "current", "currently",
        "customer", "cut", "daily", "data", "date", "day", "days", "dead", "deadline", "deal",
        "decide", "decided", "decision", "default", "delay", "delete", "deliver", "delivery", "demo",
        "depend", "depends", "deploy", "describe", "design", "detail", "details", "did", "didn't",
        "different", "direct", "discuss", "discussion", "do", "doc", "docs", "document", "does",
        "doesn't", "doing", "don't", "done", "double", "down", "draft", "drive", "drop", "due",
        "during", "each", "earlier", "early", "easy", "edit", "effect", "either", "else", "email",
        "empty", "enable", "end", "english", "enough", "ensure", "enter", "entire", "error", "errors",
        "even", "evening", "event", "ever", "every", "everyone", "everything", "exact", "exactly",
        "example", "except", "excited", "exist", "expect", "expected", "experience", "explain",
        "extra", "face", "fact", "fail", "failed", "fair", "fall", "family", "far", "fast",
        "favourite", "favorite", "feature", "feedback", "feel", "few", "field", "figure", "file",
        "files", "fill", "final", "finally", "find", "fine", "finish", "finished", "first", "fit",
        "fix", "fixed", "fixing", "flow", "focus", "folder", "follow", "following", "food", "for",
        "forget", "form", "format", "forward", "found", "four", "free", "friday", "friend", "friends",
        "from", "front", "full", "fun", "function", "further", "future", "game", "gave", "general",
        "get", "gets", "getting", "give", "given", "glad", "go", "goal", "goes", "going", "gone",
        "good", "got", "great", "group", "grow", "guess", "guide", "guys", "had", "hadn't", "half",
        "hand", "handle", "happen", "happened", "happy", "hard", "has", "hasn't", "have", "haven't",
        "having", "he", "he's", "head", "hear", "heard", "hello", "help", "helpful", "her", "here",
        "here's", "hey", "hi", "high", "him", "his", "hit", "hold", "home", "honestly", "hope",
        "hopefully", "hour", "hours", "house", "how", "however", "huge", "i", "i'd", "i'll", "i'm",
        "i've", "idea", "if", "ignore", "image", "immediately", "impact", "important", "improve",
        "in", "include", "including", "increase", "indeed", "index", "info", "information", "input",
        "inside", "install", "instead", "interest", "interested", "internal", "into", "invite",
        "invoice", "is", "isn't", "issue", "issues", "it", "it's", "item", "items", "its", "itself",
        "job", "join", "just", "keep", "keeping", "kept", "key", "kind", "knew", "know", "known",
        "label", "labels", "lack", "land", "language", "large", "last", "late", "later", "latest",
        "launch", "lead", "learn", "least", "leave", "left", "less", "let", "let's", "letter",
        "level", "life", "light", "like", "likely", "limit", "line", "lines", "link", "list",
        "listen", "little", "live", "load", "local", "log", "login", "long", "longer", "look",
        "looked", "looking", "looks", "loop", "lose", "lost", "lot", "love", "low", "lunch",
        "made", "mail", "main", "major", "make", "makes", "making", "man", "manage", "manager",
        "many", "map", "mark", "market", "match", "matter", "may", "maybe", "me", "mean", "means",
        "meant", "meet", "meeting", "member", "memory", "mention", "mentioned", "merge", "message",
        "messages", "met", "method", "middle", "might", "mind", "mine", "minor", "minute", "minutes",
        "miss", "missed", "missing", "mistake", "mode", "model", "moment", "monday", "money", "month",
        "months", "more", "morning", "most", "mostly", "move", "moved", "moving", "much", "must",
        "my", "myself", "name", "near", "nearly", "necessary", "need", "needed", "needs", "neither",
        "network", "never", "new", "news", "next", "nice", "night", "no", "nobody", "none", "normal",
        "not", "note", "notes", "nothing", "notice", "now", "number", "numbers", "obviously", "of",
        "off", "offer", "office", "often", "oh", "ok", "okay", "old", "on", "once", "one", "ones",
        "online", "only", "onto", "open", "opened", "opening", "option", "options", "or", "order",
        "orders", "organise", "organize", "original", "other", "others", "otherwise", "our", "ours",
        "out", "output", "outside", "over", "overall", "own", "owner", "package", "page", "pages",
        "paid", "pair", "paper", "part", "particular", "parts", "pass", "passed", "past", "patch",
        "path", "pause", "pay", "payment", "pending", "people", "per", "percent", "perfect",
        "perhaps", "period", "permission", "person", "personal", "phone", "pick", "picture", "piece",
        "ping", "place", "plan", "planning", "plans", "platform", "play", "please", "pls", "plus",
        "point", "points", "policy", "pool", "pop", "position", "possible", "post", "posted",
        "power", "pr", "practice", "prefer", "prepare", "present", "press", "pretty", "prevent",
        "previous", "price", "print", "prior", "priority", "private", "probably", "problem",
        "problems", "process", "product", "production", "profile", "program", "progress", "project",
        "projects", "promise", "prompt", "proper", "properly", "proposal", "protect", "prove",
        "provide", "public", "pull", "push", "pushed", "put", "putting", "quality", "query",
        "question", "questions", "queue", "quick", "quickly", "quiet", "quite", "quote", "raise",
        "ran", "range", "rate", "rather", "reach", "read", "reading", "ready", "real", "realise",
        "realize", "really", "reason", "receive", "received", "recent", "recently", "recommend",
        "record", "reduce", "ref", "reference", "refresh", "regarding", "region", "register",
        "regular", "reject", "related", "release", "relevant", "reliable", "remain", "remaining",
        "remember", "remind", "reminder", "remote", "remove", "removed", "rename", "render", "repeat",
        "replace", "replied", "reply", "report", "request", "requested", "require", "required",
        "requirements", "research", "reset", "resolve", "resolved", "resource", "respect", "respond",
        "response", "rest", "restart", "restore", "result", "results", "resume", "retry", "return",
        "returns", "review", "reviewed", "reviewing", "rewrite", "right", "risk", "road", "role",
        "roll", "room", "root", "rough", "round", "route", "row", "rule", "rules", "run", "running",
        "runs", "safe", "said", "same", "sample", "saturday", "save", "saved", "saving", "saw",
        "say", "saying", "says", "scale", "scan", "schedule", "scheduled", "schema", "scope",
        "score", "screen", "script", "scroll", "search", "second", "seconds", "section", "security",
        "see", "seeing", "seem", "seems", "seen", "select", "selected", "self", "sell", "send",
        "sending", "senior", "sense", "sent", "sentence", "separate", "series", "serious", "server",
        "service", "session", "set", "setting", "settings", "setup", "seven", "several", "share",
        "shared", "sharing", "she", "she's", "sheet", "shift", "ship", "shipped", "shipping", "short",
        "shorter", "should", "shouldn't", "show", "shown", "shows", "shut", "side", "sign", "signal",
        "signed", "similar", "simple", "simply", "since", "single", "site", "situation", "six",
        "size", "skip", "slack", "sleep", "slice", "slide", "slightly", "slow", "slower", "small",
        "smaller", "smart", "smooth", "snapshot", "so", "software", "solid", "solution", "solve",
        "some", "somebody", "somehow", "someone", "something", "sometimes", "somewhat", "somewhere",
        "soon", "sorry", "sort", "sound", "sounds", "source", "space", "span", "speak", "special",
        "specific", "spec", "speed", "spend", "spent", "split", "spot", "sprint", "stable", "stack",
        "staff", "stage", "stand", "standard", "start", "started", "starting", "starts", "state",
        "statement", "static", "status", "stay", "step", "steps", "still", "stock", "stop", "stopped",
        "storage", "store", "story", "straight", "strategy", "stream", "streaming", "street",
        "strict", "string", "strong", "structure", "stuck", "stuff", "style", "subject", "submit",
        "submitted", "subsequent", "success", "successful", "such", "suddenly", "suggest",
        "suggested", "suggestion", "suit", "summary", "summarise", "summarize", "summer", "sunday",
        "super", "support", "supported", "suppose", "sure", "surface", "switch", "sync", "system",
        "tab", "table", "tag", "take", "taken", "takes", "taking", "talk", "talked", "talking",
        "target", "task", "tasks", "team", "tech", "technical", "tell", "telling", "temp", "template",
        "ten", "tend", "term", "terms", "test", "tested", "testing", "tests", "text", "than", "thank",
        "thanks", "that", "that's", "the", "their", "theirs", "them", "theme", "themselves", "then",
        "there", "there's", "these", "they", "they'd", "they'll", "they're", "they've", "thing",
        "things", "think", "thinking", "third", "this", "those", "though", "thought", "thousand",
        "thread", "three", "through", "throw", "thursday", "thus", "ticket", "tight", "till", "time",
        "timeline", "timeout", "times", "tiny", "tip", "title", "to", "today", "together", "toggle",
        "token", "tokens", "told", "tomorrow", "tone", "tonight", "too", "took", "tool", "tools",
        "top", "topic", "total", "totally", "touch", "toward", "towards", "track", "tracking",
        "trade", "traffic", "train", "training", "transfer", "transition", "translate", "travel",
        "treat", "tree", "trend", "trial", "trick", "tried", "trigger", "trim", "trip", "trouble",
        "true", "trust", "try", "trying", "tuesday", "tune", "turn", "turned", "turns", "twice",
        "two", "type", "types", "typical", "typically", "ui", "unable", "under", "understand",
        "understood", "undo", "unexpected", "unfortunately", "unit", "unless", "unlike", "unload",
        "until", "up", "update", "updated", "updates", "updating", "upgrade", "upload", "upon",
        "upper", "upset", "urgent", "url", "us", "usage", "use", "used", "useful", "user", "users",
        "uses", "using", "usual", "usually", "valid", "validate", "value", "values", "variable",
        "variant", "various", "version", "versions", "very", "via", "video", "view", "views",
        "visible", "visit", "visual", "voice", "volume", "wait", "waiting", "wake", "walk", "want",
        "wanted", "wants", "warm", "warn", "warning", "was", "wasn't", "waste", "watch", "water",
        "way", "ways", "we", "we'd", "we'll", "we're", "we've", "weak", "weather", "web", "website",
        "wednesday", "week", "weekend", "weekly", "weeks", "weight", "weights", "weird", "welcome",
        "well", "went", "were", "weren't", "west", "what", "what's", "whatever", "when", "whenever",
        "where", "whereas", "whether", "which", "while", "white", "who", "who's", "whole", "whom",
        "whose", "why", "wide", "width", "will", "willing", "win", "window", "windows", "wire",
        "wish", "with", "within", "without", "won", "won't", "wonder", "wonderful", "word", "wording",
        "words", "work", "worked", "worker", "working", "works", "workspace", "world", "worry",
        "worse", "worst", "worth", "would", "wouldn't", "wrap", "write", "writer", "writing",
        "written", "wrong", "wrote", "yeah", "year", "years", "yellow", "yep", "yes", "yesterday",
        "yet", "you", "you'd", "you'll", "you're", "you've", "young", "your", "yours", "yourself",
        "zero", "zone",
    ]

    /// Whether either English dictionary knows the word. Indian English spells the British
    /// way ("colour", "summarise"), so either will do.
    public static func knows(_ word: String) -> Bool {
        if commonEnglish.contains(word) { return true }
        lock.lock()
        if let cached = cache[word] {
            lock.unlock()
            return cached
        }
        let known =
            NSSpellChecker.shared.checkSpelling(
                of: word, startingAt: 0, language: american, wrap: false,
                inSpellDocumentWithTag: 0, wordCount: nil
            ).location == NSNotFound
            || NSSpellChecker.shared.checkSpelling(
                of: word, startingAt: 0, language: british, wrap: false,
                inSpellDocumentWithTag: 0, wordCount: nil
            ).location == NSNotFound
        if cache.count >= cacheLimit {
            cache.removeAll(keepingCapacity: true)
        }
        cache[word] = known
        lock.unlock()
        return known
    }

    private static let american = "en"
    private static let british = "en_GB"
}
