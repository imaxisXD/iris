import Foundation
import Metal
import OSLog

/// Builds the graphics programs a model will ask for side by side, before it asks for them.
///
/// MLX has macOS build 42 to 80 small programs from source the first time a copy of Iris uses a
/// model, one after another, and macOS keeps the results for later starts. Built side by side
/// beside the rest of the load, they're there when MLX asks: the first start is seconds shorter.
/// MLX still asks for every program itself and runs what macOS gives it, so a program missing from
/// the list is built as before, and one MLX no longer asks for is only wasted work.
///
/// `gpui/brain/early-programs.txt` says which programs, per model and chip. MLX's version, the
/// models' code and their weights decide them, so `scripts/early-programs.py` writes the list and
/// tells when it's out of date.
enum EarlyPrograms {
    private static let log = Logger(subsystem: "local.iris.app", category: "engine")

    /// How many programs are built at once. Half the Mac's cores leaves the rest for the load itself,
    /// and the compiler, which takes about 30 MB more for each, small on an 8 GB Mac (8 or 10 cores).
    private static let width = max(1, min(8, ProcessInfo.processInfo.activeProcessorCount / 2))

    /// The passes begun since Iris started, one a model: MLX holds on to every program it has asked
    /// for until Iris quits, so a model loaded again needs no second one.
    private static let begun = OSAllocatedUnfairLock<[ModelChoice: Task<Void, Never>]>(initialState: [:])

    /// Starts on the programs `choice` needs and returns at once; the task ends when they're built.
    @discardableResult
    static func start(for choice: ModelChoice) -> Task<Void, Never> {
        begun.withLock { begun in
            if let pass = begun[choice] { return pass }
            let pass = Task.detached(priority: .userInitiated) {
                // Building blocks its thread, so it stays off the few that Swift's tasks share.
                await withCheckedContinuation { done in
                    DispatchQueue.global(qos: .userInitiated).async {
                        run(choice)
                        done.resume()
                    }
                }
            }
            begun[choice] = pass
            return pass
        }
    }

    private static func run(_ choice: ModelChoice) {
        guard let device = MTLCreateSystemDefaultDevice(),
              let url = Bundle.main.url(forResource: "early-programs", withExtension: "txt"),
              let file = try? Data(contentsOf: url, options: .alwaysMapped),
              let list = EarlyProgramList(
                file: file, model: choice.rawValue, chip: chip(of: device),
                macOS: ProcessInfo.processInfo.operatingSystemVersion),
              !alreadyBuilt(list, on: device)
        else { return }
        let began = ContinuousClock.now
        let programs = list.programs()
        let left = OSAllocatedUnfairLock(initialState: programs[...])
        DispatchQueue.concurrentPerform(iterations: width) { _ in
            while let next = left.withLock({ $0.popFirst() }) {
                autoreleasepool {
                    let library = build(next.source, math: next.math, logging: list.logging, on: device)
                    // The slowest programs are a single function with nothing left to choose, and macOS
                    // takes as long again to fit it to the chip when it's first used: done early too.
                    if let library, library.functionNames.count == 1,
                       let function = library.makeFunction(name: library.functionNames[0]),
                       function.functionConstantsDictionary.isEmpty {
                        _ = try? device.makeComputePipelineState(function: function)
                    }
                }
            }
        }
        log.notice("built \(programs.count) graphics programs early for \(choice.rawValue, privacy: .public) in \((ContinuousClock.now - began).formatted(), privacy: .public)")
    }

    /// The chip as MLX names it when it picks programs ("g17s"), with MLX's own way to pretend another.
    private static func chip(of device: MTLDevice) -> String {
        let pretend = ProcessInfo.processInfo.environment["MLX_METAL_GPU_ARCH"] ?? ""
        let name = pretend.isEmpty ? device.architecture.name : pretend
        return name.split(separator: "_").last.map(String.init) ?? name
    }

    /// Whether this copy of Iris has built this very list before. macOS doesn't say what it has kept,
    /// so a program that is only a mark, built here and named after the list, tells by how long it
    /// takes: 1 to 2 ms when macOS kept it, on a busy or slowed-down Mac too, and 24 ms or more on a
    /// fast one when it has to build it. It comes and goes with the programs themselves: when Iris is
    /// moved or macOS lets go of them, the mark is gone too. One that looks new by mistake only has the
    /// programs asked for again, about a tenth of a second of the processor's time beside the load; one
    /// left behind by a start that was cut short leaves the rest to MLX, as before.
    private static func alreadyBuilt(_ list: EarlyProgramList, on device: MTLDevice) -> Bool {
        var mark = """
            // Iris early programs \(list.id)
            #include <metal_stdlib>
            using namespace metal;
            template <int N> [[kernel]] void mark(device float4* a [[buffer(0)]], uint i [[thread_position_in_grid]]) {
              for (int k = 0; k < N; k++) a[i + k] = pow(a[i], N) + sin(a[k]) * exp(a[N]);
            }

            """
        for n in 1...48 { mark += "template [[host_name(\"m\(n)\")]] [[kernel]] decltype(mark<\(n)>) mark<\(n)>;\n" }
        let began = ContinuousClock.now
        _ = build(mark, math: 0, logging: list.logging, on: device)
        return ContinuousClock.now - began < .milliseconds(8)
    }

    /// Asks macOS for a program exactly as MLX does (`build_library_` in its device.cpp): macOS finds
    /// what it kept only for the same source with the same options. One that fails to build is left
    /// for MLX to meet.
    private static func build(_ source: String, math: Int, logging: Bool, on device: MTLDevice) -> MTLLibrary? {
        let options = MTLCompileOptions()
        options.mathMode = MTLMathMode(rawValue: math) ?? .safe
        options.languageVersion = if #available(macOS 27, *) { .version4_1 } else if #available(macOS 26, *) { .version4_0 } else { .version3_2 }
        options.enableLogging = logging
        return try? device.makeLibrary(source: source, options: options)
    }
}

/// One model's programs on one chip, read from `early-programs.txt`. The programs share most of
/// their text, so the file keeps each piece once and says which pieces make up which program.
struct EarlyProgramList {
    struct Program: Equatable, Sendable {
        /// MLX's math mode, which has Metal's own numbers.
        var math: Int
        var source: String
    }

    /// Changes whenever anything about the list does.
    let id: String
    /// Whether MLX, as Iris builds it, asks for programs that can log.
    let logging: Bool
    private let wanted: [Int]
    private let file: Data

    /// Nil when the file has nothing for this model on this chip and macOS. Reads only the top of the
    /// file, so it costs next to nothing when the programs turn out to be built already.
    init?(file: Data, model: String, chip: String, macOS: OperatingSystemVersion) {
        var lines = Lines(file)
        var logging: Bool?
        while let words = lines.next(), words.first != "program", words.first != "part" {
            if words.first == "logging", words.count == 2 { logging = words[1] == "yes" }
            // list <model> <chip> <oldest macOS> <id> <program> <program> …
            guard words.first == "list", words.count > 5, words[1] == model, words[2] == chip else { continue }
            let oldest = words[3].split(separator: ".").compactMap { Int($0) }
            let mac = [macOS.majorVersion, macOS.minorVersion]
            guard oldest.count == 2, !mac.lexicographicallyPrecedes(oldest), let logging else { return nil }
            let wanted = words[5...].compactMap { Int($0) }
            guard wanted.count == words.count - 5 else { return nil }
            (id, self.logging, self.wanted, self.file) = (words[4], logging, wanted, file)
            return
        }
        return nil
    }

    /// The programs, in the order to build them. Empty when the file is damaged.
    func programs() -> [Program] {
        var lines = Lines(file)
        var recipes: [(math: Int, parts: [Int])] = []
        var parts: [String] = []
        while let words = lines.next() {
            if words.first == "program", let math = words.dropFirst().first.flatMap({ Int($0) }) {
                recipes.append((math, words.dropFirst(2).compactMap { Int($0) }))
            } else if words.first == "part", words.count == 2, let size = Int(words[1]) {
                guard let piece = lines.take(size) else { return [] }
                // MLX hands Metal its text a byte at a time, so the © in it goes over as two letters.
                guard let text = String(data: piece, encoding: .isoLatin1) else { return [] }
                parts.append(text)
            }
        }
        var programs: [Program] = []
        for number in wanted {
            guard recipes.indices.contains(number), recipes[number].parts.allSatisfy(parts.indices.contains) else { return [] }
            programs.append(Program(math: recipes[number].math, source: recipes[number].parts.map { parts[$0] }.joined()))
        }
        return programs
    }

    /// The file line by line, as words, stepping over the parts' own text.
    private struct Lines {
        private let file: Data
        private var at: Data.Index

        init(_ file: Data) { self.file = file; at = file.startIndex }

        mutating func next() -> [String]? {
            guard at < file.endIndex else { return nil }
            let end = file[at...].firstIndex(of: 0x0A) ?? file.endIndex
            defer { at = min(end + 1, file.endIndex) }
            return String(decoding: file[at..<end], as: UTF8.self).split(separator: " ").map(String.init)
        }

        mutating func take(_ size: Int) -> Data? {
            guard size >= 0, size <= file.endIndex - at else { return nil }
            defer { at += size }
            return file[at..<(at + size)]
        }
    }
}
