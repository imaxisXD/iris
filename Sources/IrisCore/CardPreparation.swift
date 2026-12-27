// What a graphics card has to be asked once before it can answer at its own speed.

/// A graphics card runs small programs, and its driver builds each one the first time it's needed:
/// up to seconds apiece on a card that has never run Iris. llama.cpp uses another program for
/// another size of work, so trying one word out (what a load does) builds about half of them. The
/// rest used to be built while somebody waited, and a check could run out of time over it.
///
/// So Iris runs every size of work a check can ask for once, before it says it's ready. The driver
/// keeps what it built, for the next start too, until the driver, llama.cpp or the model changes.
public enum CardPreparation {
    /// One piece of work: `read` tokens read and the next word picked, then `guess` guessed words
    /// checked at once. `heldBack`: picked the way a Fix picks, with some words held back.
    /// `goesOn`: on top of what the shape before it read.
    public struct Shape: Hashable, Sendable {
        public let read: Int
        public let guess: Int
        public let heldBack: Bool
        public let goesOn: Bool

        public init(read: Int, guess: Int = 0, heldBack: Bool = false, goesOn: Bool = false) {
            self.read = read
            self.guess = guess
            self.heldBack = heldBack
            self.goesOn = goesOn
        }
    }

    /// Raise it when `shapes` changes: a card prepared for the old list is prepared again.
    public static let version = 1

    /// Up to this many tokens at once, llama.cpp's Vulkan part has programs for each exact number
    /// (`mul_mat_vec_max_cols` in its ggml-vulkan.cpp); above it, for a few ranges. Look there again
    /// when the pin moves.
    public static let exactSizes = 8

    /// From this many tokens in memory (the saved tones count), cards without NVIDIA's newest
    /// matrix units use other programs for a few of the same sizes.
    public static let longMemory = 1024

    /// The sizes of work that build everything a check can ask for: prompts, then the guesses. A guess
    /// of n words is n + 1 tokens (the last word written goes in front). `quick`: a card of its own,
    /// where the long memory costs under a second; on one inside the processor that reading takes too
    /// long for what it brings.
    public static func shapes(outputsMax: Int, quick: Bool) -> [Shape] {
        let guesses = (Array(2 ... exactSizes) + [16, 32]).filter { $0 <= outputsMax }
        let long = [Shape(read: longMemory)]
            + [64, 32, 16].map { Shape(read: $0, goesOn: true) }
            + guesses.filter { $0 == 8 || $0 == 16 }.map { Shape(read: 1, guess: $0 - 1, goesOn: true) }
        // Reads of 256, 32 and 16 build nothing these and the guesses don't (counted on NVIDIA's and
        // AMD's programs, Tiny and Fast).
        return [Shape(read: 512), Shape(read: 128, goesOn: true), Shape(read: 56, goesOn: true), Shape(read: 64)]
            + (quick ? long : [])
            // The side-by-side sessions start from the end, so what comes last is what shares no
            // program with the reads at the front: the guesses with programs of their own.
            + guesses.filter { $0 > exactSizes }.map { Shape(read: 1, guess: $0 - 1) }
            + guesses.filter { $0 <= exactSizes }.map { Shape(read: 1, guess: $0 - 1) }
            // Whatever a session runs after this is picked this way too, so nothing comes after it.
            + [Shape(read: 1, heldBack: true)]
    }

    /// What Iris remembers about a card (with this llama.cpp and model), and for which `driver`.
    public struct Record: Equatable, Sendable {
        public var driver: String
        /// Preparations begun since the last finished one: Iris was closed, or the driver ended it.
        public var unfinished: Int
        public var finished: Int

        public init(driver: String = "", unfinished: Int = 0, finished: Int = 0) {
            self.driver = driver
            self.unfinished = unfinished
            self.finished = finished
        }

        public init?(text: String) {
            let parts = text.split(whereSeparator: \.isWhitespace)
            guard parts.count == 3, let unfinished = Int(parts[0]), let finished = Int(parts[1]),
                  unfinished >= 0, finished >= 0 else { return nil }
            self.init(driver: String(parts[2]), unfinished: unfinished, finished: finished)
        }

        public var text: String { "\(unfinished) \(finished) \(driver)\n" }

        public var begun: Record { Record(driver: driver, unfinished: min(unfinished, 99) + 1, finished: finished) }
        public var done: Record { Record(driver: driver, finished: min(finished, 99) + 1) }

        /// For a card that was given up on and is being tried again (`LlamaCardRecord.isProving`): one
        /// more go however many never finished, or it would be back in use with nothing to show for it.
        public var onceMore: Record { Record(driver: driver, unfinished: min(unfinished, mostTries - 1), finished: finished) }

        /// What still counts now that the driver says it's `driver`: nothing, when it was another one.
        public func under(_ driver: String) -> Record { driver == self.driver ? self : Record(driver: driver) }
    }

    /// The first word of a load takes this long only when the driver is building programs for it.
    static let slowFirstWord = 3.0
    /// Under this, the driver had the first word's programs ready, or builds them so fast that nobody
    /// waits long for the others.
    static let quickFirstWord = 1.0
    /// A card that didn't get through this many times in a row is left alone: Iris has to start.
    static let mostTries = 3

    /// Whether to ask the driver who it is, which takes a quarter of a second. A new one has nothing
    /// ready, so a prepared card with a quick first word needn't be asked: its start does nothing new.
    /// Nor one that holds only part of the model (`wholeModel`), which is left as it is: the processor
    /// would have to read everything too, which can take longer than the building it saves.
    public static func asksDriver(_ record: Record, wholeModel: Bool, firstWordSeconds: Double) -> Bool {
        wholeModel && ((record.finished == 0 && record.unfinished < mostTries) || firstWordSeconds >= quickFirstWord)
    }

    /// Whether the card still has programs to build, `record` being `under` its driver. A card that was
    /// prepared and is slow at its first word all the same has forgotten them (its driver's folder was
    /// emptied): once more, but only once, so a card that is simply that slow isn't prepared at every
    /// start. Not when the driver doesn't say who it is: the next one couldn't be told from it, and
    /// would count as prepared.
    public static func isNeeded(_ record: Record, firstWordSeconds: Double) -> Bool {
        guard !record.driver.isEmpty, record.unfinished < mostTries else { return false }
        return record.finished == 0 || (record.finished == 1 && firstWordSeconds >= slowFirstWord)
    }

    /// Graphics memory one of the sessions working side by side may take: twice what Tiny and Fast
    /// were seen to need.
    static let roomEach: UInt64 = 256 * 1024 * 1024

    /// How many sessions the card has memory for. llama.cpp can crash when there's none left for it, so
    /// it's room for each session and as much again for everybody else's windows. 0 leaves the card as
    /// it is. So does a driver that doesn't say how much is free: it reports all of it, which can't be
    /// true with a model on the card.
    public static func room(freeBytes: UInt64, totalBytes: UInt64) -> Int {
        freeBytes < totalBytes ? max(0, Int(clamping: freeBytes / roomEach) - 1) : 0
    }

    /// How many shapes to run side by side, at most `room`: drivers build on the processor, one program
    /// a thread. `threads`: all that the processor runs at once, less one for everything else. Four is
    /// what llama.cpp's own tests run on one card. One at a time after a preparation that never
    /// finished, in case working side by side is what the driver couldn't take.
    public static func atOnce(_ record: Record, cores: Int, threads: Int, room: Int) -> Int {
        if record.unfinished > 0 || cores < 2 { return 1 }
        return min(room, 4, max(2, threads - 1))
    }
}
