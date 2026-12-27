import Foundation
import Testing
@testable import IrisEngine

/// The graphics programs a first start builds early: reading the list, and holding it to what Iris uses.
struct EarlyProgramsTests {
    static let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    static let shipped = root.appendingPathComponent("gpui/brain/early-programs.txt")

    private func mac(_ major: Int, _ minor: Int = 0) -> OperatingSystemVersion {
        OperatingSystemVersion(majorVersion: major, minorVersion: minor, patchVersion: 0)
    }

    /// Two programs that share their first piece, whose text has an empty line, a line that looks like
    /// the file's own, and a ©.
    private let small = Data("""
        A list for the tests.

        logging yes
        list fast g13g 15.0 aaaa 0 1
        list fast g17g 26.2 bbbb 1
        list tiny g13g 15.0 cccc 7
        program 0 0 1
        program 2 0 2
        part 26
        // ©
        part 3

        program 0 9

        part 4
        one

        part 4
        two

        """.utf8)

    @Test func everyProgramComesBackWordForWord() throws {
        let list = try #require(EarlyProgramList(file: small, model: "fast", chip: "g13g", macOS: mac(15)))
        #expect(list.id == "aaaa")
        #expect(list.logging)
        // The two bytes of the © are two letters, as they are when MLX hands Metal its text.
        let shared = "// \u{C2}\u{A9}\npart 3\n\nprogram 0 9\n"
        #expect(list.programs() == [.init(math: 0, source: shared + "one\n"), .init(math: 2, source: shared + "two\n")])
    }

    @Test func nothingForAnotherModelChipOrAnOlderMac() {
        #expect(EarlyProgramList(file: small, model: "best", chip: "g13g", macOS: mac(26, 5)) == nil)
        #expect(EarlyProgramList(file: small, model: "fast", chip: "g18g", macOS: mac(26, 5)) == nil)
        #expect(EarlyProgramList(file: small, model: "fast", chip: "g17g", macOS: mac(26, 1)) == nil)
        #expect(EarlyProgramList(file: small, model: "fast", chip: "g17g", macOS: mac(26, 2))?.id == "bbbb")
        #expect(EarlyProgramList(file: small, model: "fast", chip: "g17g", macOS: mac(27))?.id == "bbbb")
    }

    /// A list that asks for what isn't there gives nothing to build, and so does a file cut short
    /// anywhere: never half a program, and never a crash.
    @Test func aDamagedListBuildsNothing() throws {
        #expect(EarlyProgramList(file: small, model: "tiny", chip: "g13g", macOS: mac(15))?.programs() == [])
        let whole = try #require(EarlyProgramList(file: small, model: "fast", chip: "g13g", macOS: mac(15))).programs()
        for size in 0..<small.count {
            let programs = EarlyProgramList(file: small.prefix(size), model: "fast", chip: "g13g", macOS: mac(15))?.programs() ?? []
            #expect(programs.allSatisfy(whole.contains), "cut at \(size)")
        }
        for bytes in [Data(), Data("list".utf8), Data([0xFF, 0x0A, 0x00]), Data("logging yes\nlist fast g13g 15.0 a 0\nprogram 0 0\npart -5\npart 99999999999999999999\n".utf8)] {
            #expect(EarlyProgramList(file: bytes, model: "fast", chip: "g13g", macOS: mac(15))?.programs() ?? [] == [])
        }
    }

    /// Loaded again after a rest, or by two callers at once: the programs are asked for once.
    @Test func oncePerModel() {
        #expect(EarlyPrograms.start(for: .tiny) == EarlyPrograms.start(for: .tiny))
        #expect(EarlyPrograms.start(for: .tiny) != EarlyPrograms.start(for: .fast))
    }

    /// Every model Iris offers, on every chip a Mac has had, as whole programs.
    @Test(arguments: ModelChoice.allCases.filter(\.isOffered))
    func theShippedListCovers(_ model: ModelChoice) throws {
        let file = try Data(contentsOf: Self.shipped)
        for generation in 13...17 {
            for kind in ["g", "s", "c", "d"] where !(generation > 15 && kind == "d") {
                let list = try #require(EarlyProgramList(file: file, model: model.rawValue, chip: "g\(generation)\(kind)", macOS: mac(26, 2)), "\(model) on g\(generation)\(kind)")
                let programs = list.programs()
                #expect(programs.count > 30)
                #expect(programs.allSatisfy { $0.source.contains("#include <metal_stdlib>") && $0.source.contains("[[kernel]]") })
            }
        }
    }

    /// MLX, the models' code and the weights decide which programs are asked for. When one of them
    /// changes, this fails until the list is made again (scripts/early-programs.py says how).
    @Test func theShippedListIsForTodaysModels() throws {
        let ask = Process()
        ask.executableURL = Self.root.appendingPathComponent("scripts/early-programs.py")
        ask.arguments = ["fresh"]
        let said = Pipe()
        ask.standardError = said
        try ask.run()
        let words = String(decoding: said.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        ask.waitUntilExit()
        #expect(ask.terminationStatus == 0, "\(words)")
    }
}
