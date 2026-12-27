import Foundation
import MLX
@testable import MLXLLM
import MLXLMCommon
import MLXNN
import Testing
@testable import IrisCore
@testable import IrisEngine

/// The Mac's model with an add-on (`Qwen35Model.takeAddon`): one set of weights that answers in two ways.
/// On a small made-up model, so nothing is downloaded.
@Suite(.serialized) struct AddonModelTests {

    /// The model with its add-on says what the sums say it should, and the model without says to the
    /// last bit what it said before: both when it reads a prompt and word by word, where every layer
    /// runs as one compiled step.
    @Test func bothAnswerAsTheyShould() throws {
        let model = try smallModel(), addon = smallAddon()
        let before = answers(model)
        let reference = answers(try dense(model, with: addon))

        try model.takeAddon(addon)
        let twin = try #require(model.withAddon.model)
        // One after the other and back again: what one compiled is no use to the other.
        for round in 1 ... 2 {
            #expect(zip(answers(model), before).allSatisfy { arrayEqual($0, $1).item(Bool.self) },
                    "round \(round): the model itself changed")
            for (step, (got, want)) in zip(answers(twin), reference).enumerated() {
                let size = abs(want).max().item(Float.self), off = abs(got - want).max().item(Float.self)
                #expect(off < size * 0.01, "round \(round), step \(step): off by \(off) of \(size)")
            }
        }
        let change = zip(before, reference).map { abs($0 - $1).max().item(Float.self) }.max() ?? 0
        #expect(change > 0.05, "an add-on that changes nothing proves nothing")
    }

    /// The second model is made of the first one's own memory.
    @Test func theWeightsAreShared() throws {
        let model = try smallModel()
        let names = Set(model.parameters().flattened().map(\.0))
        let size = model.parameters().flattened().reduce(0) { $0 + $1.1.nbytes }
        try model.takeAddon(smallAddon())
        #expect(Set(model.parameters().flattened().map(\.0)) == names, "the second model isn't listed as a part of the first")
        #expect(model.parameters().flattened().reduce(0) { $0 + $1.1.nbytes } == size)

        func place(_ array: MLXArray) -> UInt {
            array.asData(access: .noCopy).data.withUnsafeBytes { UInt(bitPattern: $0.baseAddress) }
        }
        let twin = try #require(model.withAddon.model)
        let theirs = Dictionary(uniqueKeysWithValues: twin.parameters().flattened())
        for (name, array) in model.parameters().flattened() {
            #expect(try place(#require(theirs[name])) == place(array), "\(name) is there twice")
        }
        // The joined projections begin where the first of their parts does.
        for group in groups {
            let at = "language_model.model." + group.at, owner = at.split(separator: ".").dropLast().joined(separator: ".")
            #expect(try place(#require(theirs[at + ".joined.weight"])) == place(#require(theirs["\(owner).\(group.parts[0].0).weight"])), "\(at)")
        }
        #expect(theirs.count == names.count + groups.count * 4)
    }

    /// Unloading drops the first; nothing keeps the second, or either one of them the other.
    @Test func bothAreLetGoOf() throws {
        weak var first: Qwen35Model?
        weak var second: Qwen35Model?
        try autoreleasepool {
            let model = try smallModel()
            try model.takeAddon(smallAddon())
            first = model
            second = model.withAddon.model
            #expect(second != nil)
            if let second { _ = answers(second) }
            _ = answers(model)
        }
        #expect(first == nil && second == nil)
    }

    /// Damaged, cut short, or for another model: refused, and the model goes on as it was.
    @Test func oneThatDoesNotFitChangesNothing() throws {
        let model = try smallModel()
        let before = answers(model)
        var missing = smallAddon(), more = smallAddon(), narrow = smallAddon(), last = smallAddon()
        missing["layers.2.mlp.addon_out.b"] = nil
        more["layers.9.mlp.addon_out.b"] = MLXArray.zeros([4, 4])
        narrow["layers.0.linear_attn.addon_in.b"] = MLXArray.zeros([Self.rank, 100])
        // The very last one it looks at, once everything else fitted.
        last["layers.\(Self.layers - 1).mlp.addon_out.a.weight"] = MLXArray.zeros([Self.rank, 3], type: UInt32.self)
        for (name, addon) in ["nothing": [:], "a part missing": missing, "a part too many": more,
                              "another size": narrow, "the last part wrong": last] {
            #expect(throws: AddonMismatch.self, "\(name)") { try model.takeAddon(addon) }
            #expect(model.withAddon.model == nil, "\(name)")
            #expect(zip(answers(model), before).allSatisfy { arrayEqual($0, $1).item(Bool.self) }, "\(name)")
        }
        // And it still takes one that does.
        try model.takeAddon(smallAddon())
        #expect(model.withAddon.model != nil)
    }

    /// Until an add-on is public there's nothing to fetch, move, delete or pay for; and one is only ever
    /// taken for the very model it was trained on.
    @Test func whatEachModelHas() {
        for choice in ModelChoice.allCases {
            #expect((choice.addonFile != nil) == (FixAddon.made(for: choice.rawValue) != nil), "\(choice)")
            guard let made = choice.addonFile else { continue }
            #expect(made.fits == choice.pinnedRevision, "\(choice): trained on another upload of the model")
            #expect(made.sha256.count == 64 && made.bytes > 1_000_000)
            if made.revision == nil {
                #expect(choice.addonURL == nil && choice.addon == nil)
                #expect(choice.totalDownloadBytes == choice.downloadBytes)
                #expect(!choice.movedPaths.contains { $0.contains("fix") } && !choice.ownPaths.contains { $0.contains("fix") })
            } else {
                #expect(made.revision?.count == 40)
                #expect(choice.totalDownloadBytes == choice.downloadBytes + made.bytes)
                // A snapshot and the list of what's in it, for the model and for its add-on, and the note of
                // how loading the add-on went.
                #expect(choice.movedPaths.count == 5 && choice.ownPaths.count == 6)
                #expect(choice.movedPaths.filter { $0.hasSuffix(".load") }.count == 1)
            }
        }
    }

    /// The same words read with the add-on are no start for an answer without it.
    @Test func aPromptReadOneWayIsNotUsedTheOther() {
        let store = PrefixStore(capacity: 2), words = Array(100 ..< 140)
        store.storeLastPrompt(
            PrefixStore.Entry(tokens: Array(words.dropLast()), suffixCount: 0, cache: [KVCacheSimple()]),
            addon: true, ifGeneration: store.currentGeneration())
        #expect(store.lastPrompt(matching: words, addon: true) != nil)
        #expect(store.lastPrompt(matching: words, addon: false) == nil)
    }

    // MARK: A small model

    private static let layers = 4, rank = 8, hidden = 256, ffn = 512, words = 512

    private func configuration() throws -> Qwen35Configuration {
        // Three layers of the one kind and one of the other, with Fast and Tiny's own state heads.
        try JSONDecoder().decode(Qwen35Configuration.self, from: Data("""
        {"model_type": "qwen3_5", "text_config": {
          "model_type": "qwen3_5_text", "hidden_size": \(Self.hidden), "num_hidden_layers": \(Self.layers),
          "intermediate_size": \(Self.ffn), "num_attention_heads": 4, "num_key_value_heads": 2, "head_dim": 64,
          "linear_num_key_heads": 16, "linear_num_value_heads": 16, "linear_key_head_dim": 128,
          "linear_value_head_dim": 128, "linear_conv_kernel_dim": 4, "vocab_size": \(Self.words),
          "full_attention_interval": 4, "tie_word_embeddings": true}}
        """.utf8))
    }

    /// With random weights, stored in 4 bits as the real ones are.
    private func smallModel() throws -> Qwen35Model {
        MLXRandom.seed(7)
        let model = Qwen35Model(try configuration())
        quantize(model: model, groupSize: 64, bits: 4)
        model.train(false)
        eval(model.parameters())
        try model.prepare()
        return model
    }

    /// Every group of projections: where its thin matrices go, and what they're added to, with each
    /// one's width.
    private var groups: [(at: String, width: Int, parts: [(String, Int)])] {
        let state = 16 * 128
        return (0 ..< Self.layers).flatMap { i -> [(at: String, width: Int, parts: [(String, Int)])] in
            let block: [(at: String, width: Int, parts: [(String, Int)])] = (i + 1) % 4 == 0
                ? [("layers.\(i).self_attn.addon_in", Self.hidden, [("q_proj", 512), ("k_proj", 128), ("v_proj", 128)]),
                   ("layers.\(i).self_attn.addon_out", 256, [("o_proj", Self.hidden)])]
                : [("layers.\(i).linear_attn.addon_in", Self.hidden,
                    [("in_proj_qkv", state * 3), ("in_proj_z", state), ("in_proj_b", 16), ("in_proj_a", 16)]),
                   ("layers.\(i).linear_attn.addon_out", state, [("out_proj", Self.hidden)])]
            return block + [("layers.\(i).mlp.addon_in", Self.hidden, [("gate_proj", Self.ffn), ("up_proj", Self.ffn)]),
                            ("layers.\(i).mlp.addon_out", Self.ffn, [("down_proj", Self.hidden)])]
        }
    }

    private func smallAddon() -> [String: MLXArray] {
        MLXRandom.seed(11)
        var out: [String: MLXArray] = [:]
        for group in groups {
            let a = quantized(MLXRandom.normal([Self.rank, group.width]) * 0.05, groupSize: 64, bits: 4)
            out[group.at + ".a.weight"] = a.wq
            out[group.at + ".a.scales"] = a.scales
            out[group.at + ".a.biases"] = a.biases
            out[group.at + ".b"] = MLXRandom.normal([Self.rank, group.parts.reduce(0) { $0 + $1.1 }]) * 0.05
        }
        eval(Array(out.values))
        return out
    }

    /// The same model written out in full, with the thin matrices worked into its weights: what the add-on
    /// stands for, by the plainest way there is.
    private func dense(_ model: Qwen35Model, with addon: [String: MLXArray]) throws -> Qwen35Model {
        func full(_ of: [String: MLXArray], _ name: String) throws -> MLXArray {
            dequantized(try #require(of[name + ".weight"]), scales: try #require(of[name + ".scales"]),
                        biases: of[name + ".biases"], groupSize: 64, bits: 4)
        }
        let stored = Dictionary(uniqueKeysWithValues: model.parameters().flattened())
        var weights = stored.filter { !$0.key.hasSuffix(".scales") && !$0.key.hasSuffix(".biases") }
        for key in stored.keys where key.hasSuffix(".scales") {
            let name = String(key.dropLast(".scales".count))
            weights[name + ".weight"] = try full(stored, name)
        }
        for group in groups {
            let a = try full(addon, group.at + ".a"), b = try #require(addon[group.at + ".b"])
            let owner = "language_model.model." + group.at.split(separator: ".").dropLast().joined(separator: ".")
            var start = 0
            for (part, width) in group.parts {
                let name = "\(owner).\(part).weight"
                weights[name] = try #require(weights[name]) + b[0..., start ..< start + width].transposed().matmul(a)
                start += width
            }
        }
        let out = Qwen35Model(try configuration())
        try out.update(parameters: ModuleParameters.unflattened(weights), verify: [.noUnusedKeys, .allModelKeysSet])
        out.train(false)
        eval(out.parameters())
        return out
    }

    /// What a model makes of a prompt of 40 words and of 3 more, one at a time.
    private func answers(_ model: Qwen35Model) -> [MLXArray] {
        guard let cache = try? model.newCache(parameters: nil) else { return [] }
        let words = (0 ..< 43).map { Int32(($0 * 37 + 11) % Self.words) }
        var out = [model(MLXArray(words[..<40]).expandedDimensions(axis: 0), cache: cache)[0..., -1]]
        for word in words[40...] { out.append(model(MLXArray([word]).expandedDimensions(axis: 0), cache: cache)[0..., -1]) }
        eval(out)
        return out
    }
}
