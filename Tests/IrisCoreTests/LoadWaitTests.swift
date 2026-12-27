import Foundation
import MLX
import MLXNN
import Testing
@testable import IrisCore
@testable import IrisEngine
@testable import MLXLMCommon

/// Opening the panel on a sleeping model asks for the model twice: getting it ready starts the load, and
/// the check waits for that same load. Now and then (one time in 200 in one run, every other time in
/// another) the check woke before the load's own caller had marked the model loaded, found it "still
/// loading", and ended in "couldn't finish that. one more go?".
///
/// These load a stand-in model (no files, no graphics chip) through the real `Engine.load` and the real
/// check. A check that gets as far as the model ends in `ReachedTheModel`, which is as good as answered here.
@Suite(.timeLimit(.minutes(1))) struct LoadWaitTests {

    // MARK: The checks that wait are answered

    /// The load's own caller is held back until every check is done, so the checks always wake first.
    @Test(arguments: [1, 2, 5]) func aCheckThatWakesFirstIsAnswered(checks count: Int) async throws {
        let checksDone = Door()
        let stage = await Stage(beforeCallerGoesOn: { await checksDone.pass() })
        let caller = await stage.load(.fast)
        let checks = await stage.waitingChecks(count)
        await stage.fast.open()
        for check in checks { #expect(await check.value == .reachedTheModel) }
        await checksDone.open()
        let model = try await caller.value
        #expect(await stage.told.filter(\.isReady) == [.ready(.fast)], "said once, not once for everyone waiting")
        #expect(try await stage.engine.load(.fast) === model)
        #expect(await stage.models.made == [.fast], "one load for everyone")
    }

    /// The same with nobody held back, whoever wakes first.
    @Test func checksAndTheCallerTogether() async throws {
        for _ in 0..<50 {
            let stage = await Stage()
            let caller = await stage.load(.fast)
            let checks = await stage.waitingChecks(3)
            await stage.fast.open()
            for check in checks { #expect(await check.value == .reachedTheModel) }
            _ = try await caller.value
        }
    }

    // MARK: A load that was let go of stays let go of

    /// The stand-in doesn't notice it was cancelled and brings its model in anyway: nobody gets it.
    @Test func letGoWhileLoading() async throws {
        let stage = await Stage()
        let caller = await stage.load(.fast)
        let checks = await stage.waitingChecks(2)
        await stage.engine.unload()
        await stage.fast.open()
        for check in checks { #expect(await check.value == .cancelled) }
        await #expect(throws: CancellationError.self) { try await caller.value }
        #expect(await stage.told == [.idle, .loading, .idle])

        // And the next one is a load of its own.
        _ = try await stage.engine.load(.fast)
        #expect(await stage.engine.state == .ready(.fast))
        #expect(await stage.models.made == [.fast, .fast])
    }

    /// A Fix is pushed harder or softer to go with the weights it was made for (`FixAddon`), so one made
    /// for the model with its add-on isn't answered by a model that came back without it.
    @Test func aFixForTheAddonIsNotAnsweredWithoutIt() async throws {
        let stage = await Stage()
        await stage.fast.open()
        _ = try await stage.engine.load(.fast)
        #expect(try await stage.engine.fixProtocol() == ModelChoice.fast.fixProtocol, "nothing in memory to push for")
        #expect(await stage.check(cacheKey: "fix-v2:1") == .reachedTheModel)
        #expect(await stage.check(cacheKey: "fix-v2:1+addon-fast") == .cancelled)
    }

    /// Let go of in the moment the model is in and nobody waiting for it has woken yet.
    @Test func letGoBeforeAnyoneWakes() async throws {
        let stage = await Stage()
        let caller = await stage.load(.fast)
        let checks = await stage.waitingChecks(2)
        // Only waits for the model to be ready, so nothing later on would notice that it's gone.
        let waiter = await stage.waitingForReady()
        let engine = stage.engine
        let once = Once()
        await engine.observe { state in
            // The engine says so from inside itself, before anything that waits for it can go on.
            if state == .ready(.fast), once.first() { engine.assumeIsolated { $0.unload() } }
        }
        await stage.fast.open()
        for check in checks { #expect(await check.value == .cancelled) }
        await #expect(throws: CancellationError.self) { try await caller.value }
        await #expect(throws: CancellationError.self) { try await waiter.value }
        #expect(await stage.engine.state == .idle)
        _ = try await stage.engine.load(.fast)
        #expect(await stage.models.made == [.fast, .fast], "the model that was let go of didn't come back")
    }

    /// Switched to another model, which is in before the first one or after it.
    @Test(arguments: [true, false]) func switchedWhileLoading(theNewOneFirst: Bool) async throws {
        let stage = await Stage()
        let first = await stage.load(.fast)
        let checks = await stage.waitingChecks(2)
        let second = await stage.load(.tiny)
        for door in theNewOneFirst ? [stage.tiny, stage.fast] : [stage.fast, stage.tiny] {
            await door.open()
            if door === stage.fast {
                for check in checks { #expect(await check.value == .cancelled) }
                await #expect(throws: CancellationError.self) { try await first.value }
            } else {
                _ = try await second.value
            }
        }
        #expect(await stage.engine.state == .ready(.tiny))
        #expect(await !stage.told.contains(.ready(.fast)))
        #expect(try await stage.engine.load(.tiny) === second.value)
        #expect(await stage.models.made == [.fast, .tiny])
    }

    // MARK: A load that fails

    @Test func aLoadThatFailsIsHeardByEveryone() async throws {
        let stage = await Stage()
        await stage.models.failNext()
        let caller = await stage.load(.fast)
        let checks = await stage.waitingChecks(2)
        await stage.fast.open()
        for check in checks { #expect(await check.value == .theLoadFailed) }
        await #expect(throws: BrokenModel.self) { try await caller.value }
        #expect(await stage.engine.state.failure != nil)
        #expect(await !stage.told.contains(.ready(.fast)))

        // The next try isn't held up by the one that failed.
        let again = await stage.load(.fast)
        #expect(await stage.waitingChecks(1)[0].value == .reachedTheModel)
        _ = try await again.value
        #expect(await stage.engine.state == .ready(.fast))
    }
}

// MARK: - The stage

/// An engine whose models are stand-ins, each behind a door the test opens.
private struct Stage {
    let engine = Engine()
    let fast = Door(), tiny = Door()
    let models = Models()
    private let heard = Heard()

    init(beforeCallerGoesOn: @escaping @Sendable () async -> Void = {}) async {
        await engine.use(.init(
            model: { [fast, tiny, models] choice in
                let fails = await models.start(choice)
                await (choice == .fast ? fast : tiny).pass()
                if fails { throw BrokenModel() }
                return standInModel()
            },
            beforeCallerGoesOn: beforeCallerGoesOn))
        await engine.observe { [heard] in heard.add($0) }
    }

    /// Everything the engine said about itself, in order.
    var told: [EngineState] { get async { heard.all } }

    /// Asks for a model, and comes back once the load is under way.
    func load(_ choice: ModelChoice) async -> Task<ModelContainer, Error> {
        let before = await models.made.count
        let task = Task { try await engine.load(choice) }
        while await models.made.count == before { await Task.yield() }
        return task
    }

    /// Checks that are waiting for the load under way: the engine counts a check and goes straight on to
    /// wait, so once it has counted them all, they all wait.
    func waitingChecks(_ count: Int) async -> [Task<Outcome, Never>] {
        let before = await engine.activeGenerations
        let checks = (0..<count).map { _ in Task { await check() } }
        while await engine.activeGenerations < before + count { await Task.yield() }
        return checks
    }

    /// The same for someone who asks for the model to be ready and nothing more.
    func waitingForReady() async -> Task<Void, Error> {
        let before = await engine.activeRequests
        let waiter = Task { try await engine.ensureReady() }
        while await engine.activeRequests == before { await Task.yield() }
        return waiter
    }

    func check(cacheKey: String? = nil) async -> Outcome {
        do {
            let request = GenerationRequest.legacy(
                turns: Prompts.fixTurns(for: "teh cat", editFix: false, markedChunks: nil),
                temperature: 0, maxTokens: 4, cacheKey: cacheKey, priority: .foreground)
            for try await _ in engine.stream(request) {}
            return .ended
        } catch is ReachedTheModel { return .reachedTheModel
        } catch is CancellationError { return .cancelled
        } catch is BrokenModel { return .theLoadFailed
        } catch { return .other("\(error)") }
    }
}

private enum Outcome: Equatable { case reachedTheModel, cancelled, theLoadFailed, ended, other(String) }
private struct ReachedTheModel: Error {}
private struct BrokenModel: Error {}

extension Engine {
    fileprivate func use(_ standIns: StandIns) {
        self.standIns = standIns
        // Any name will do: a model given by name isn't looked for on this Mac.
        configurationOverride = ModelConfiguration(id: "stand-in/model")
        preferredChoice = .fast
        setLightMode(true)
    }
}

/// Which models were asked for.
private actor Models {
    private(set) var made: [ModelChoice] = []
    private var nextFails = false
    func failNext() { nextFails = true }
    func start(_ choice: ModelChoice) -> Bool {
        made.append(choice)
        defer { nextFails = false }
        return nextFails
    }
}

/// Holds whoever comes to it until it's opened, cancelled or not. Open, it stays open.
private actor Door {
    private var isOpen = false
    private var waiting: [CheckedContinuation<Void, Never>] = []
    func pass() async {
        if !isOpen { await withCheckedContinuation { waiting.append($0) } }
    }
    func open() {
        isOpen = true
        waiting.forEach { $0.resume() }
        waiting = []
    }
}

private final class Heard: @unchecked Sendable {
    private let lock = NSLock()
    private var states: [EngineState] = []
    func add(_ state: EngineState) { lock.withLock { states.append(state) } }
    var all: [EngineState] { lock.withLock { states } }
}

private final class Once: @unchecked Sendable {
    private let lock = NSLock()
    private var done = false
    func first() -> Bool { lock.withLock { defer { done = true }; return !done } }
}

private func standInModel() -> ModelContainer {
    ModelContainer(context: ModelContext(
        configuration: ModelConfiguration(id: "stand-in/model"), model: StandInModel(),
        processor: StandInReader(), tokenizer: StandInTokenizer()))
}

/// The first thing a check asks of a model is to read its prompt, so this is how far one gets.
private struct StandInReader: UserInputProcessor {
    func prepare(input: UserInput) async throws -> LMInput { throw ReachedTheModel() }
}

private final class StandInModel: Module, LanguageModel {
    func prepare(
        _ input: LMInput, cache: [KVCache], state: LMOutput.State?, prefill: PrefillParameters
    ) throws -> PrepareResult { throw ReachedTheModel() }
    func newCache(parameters: GenerateParameters?) throws -> [KVCache] { [] }
    func callAsFunction(_ inputs: MLXArray, cache: [KVCache]?) -> MLXArray { inputs }
    func sanitize(weights: [String: MLXArray]) throws -> [String: MLXArray] { weights }
}

private struct StandInTokenizer: MLXLMCommon.Tokenizer {
    func encode(text: String, addSpecialTokens: Bool) -> [Int] { [] }
    func decode(tokenIds: [Int], skipSpecialTokens: Bool) -> String { "" }
    func convertTokenToId(_ token: String) -> Int? { nil }
    func convertIdToToken(_ id: Int) -> String? { nil }
    var bosToken: String? { nil }
    var eosToken: String? { nil }
    var unknownToken: String? { nil }
    func applyChatTemplate(
        messages: [[String: any Sendable]], tools: [[String: any Sendable]]?,
        additionalContext: [String: any Sendable]?
    ) throws -> [Int] { throw ReachedTheModel() }
}
