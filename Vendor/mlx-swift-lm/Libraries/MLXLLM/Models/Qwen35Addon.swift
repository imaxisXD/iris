//  Iris: not in upstream mlx-swift-lm.

import Foundation
import MLX
import MLXLMCommon
import MLXNN

/// One projection, or several that read the same input, with two thin matrices added to what it
/// gives: `x W + (x a) b`. `a` is kept as the last rows of `W`, so `x a` comes out of the same matrix
/// product and only `b` costs a step of its own.
final class ThinAddition: Module {
    let joined: QuantizedLinear
    let b: MLXArray

    init(joined: QuantizedLinear, b: MLXArray) {
        self.joined = joined
        self.b = b
    }

    func callAsFunction(_ x: MLXArray) -> MLXArray {
        let out = b.dim(1), both = joined(x)
        return addMM(both[.ellipsis, ..<out], both[.ellipsis, out...], b)
    }
}

/// An add-on that wasn't made for this model, or isn't all there.
public struct AddonMismatch: Error, CustomStringConvertible {
    public let description: String
    public init(description: String) { self.description = description }
}

/// Holds the model that has the add-on. A plain object between the two, so that the one isn't
/// taken for a part of the other: its weights would be listed and counted twice.
public final class AddonBox {
    public internal(set) var model: Qwen35Model?
}

extension Qwen35Model {
    /// Makes `withAddon.model`: this model with the thin matrices of `addon` on every projection, for
    /// the requests that want it. This one goes on answering exactly as before.
    ///
    /// The two share their weights. Each group of projections is stored once more with its `a` right
    /// behind it, and both models then read that storage, so all it adds to memory is the add-on.
    ///
    /// `addon` names them by where they go: `layers.3.mlp.addon_in.a.weight` (`.scales`, `.biases`:
    /// quantized as the projections are) and `layers.3.mlp.addon_in.b`. Everything in it is checked
    /// before anything here changes, so a file that doesn't fit leaves the model as it was. That it was
    /// trained with these very weights can't be seen from it: that's for the caller to know.
    ///
    /// Call it as the model is loaded, before it has answered anything.
    public func takeAddon(_ addon: [String: MLXArray]) throws {
        /// Projections that read the same input, joined with the thin matrix that goes with them.
        struct Group {
            let owner: Module
            let names: [String]
            let projection: FusedQuantizedLinearProjection
            let addition: ThinAddition

            /// Has the model itself read them from their new storage, and returns what its twin gets.
            func install(as name: String) throws -> [(String, Module)] {
                let views = Array(zip(names, projection.sourceViews as [Module]))
                try Group.set(owner, views)
                return views + [(name, addition)]
            }

            static func set(_ module: Module, _ parts: [(String, Module)]) throws {
                let values: [String: NestedItem<String, Module>] = Dictionary(
                    uniqueKeysWithValues: parts.map { ($0.0, .value($0.1)) })
                try module.update(modules: ModuleChildren(values: values), verify: [.noUnusedKeys])
            }
        }
        struct Layer {
            let block: (into: Group, out: Group)
            let mlp: (into: Group, out: Group)
            /// Not evaluated yet: a layer's are written, and what they replace let go of, before the next's.
            var pending: [MLXArray] = []
        }

        var used = 0
        func group(_ at: String, _ owner: Module, _ parts: [(String, Linear)], pending: inout [MLXArray]) throws -> Group {
            guard let weight = addon[at + ".a.weight"], let scales = addon[at + ".a.scales"],
                let biases = addon[at + ".a.biases"], let b = addon[at + ".b"]
            else { throw AddonMismatch(description: "nothing for \(at)") }
            used += 4
            guard let first = parts[0].1 as? QuantizedLinear, weight.ndim == 2, b.ndim == 2,
                b.dim(0) == weight.dim(0), b.dtype.isFloatingPoint,
                b.dim(1) == parts.reduce(0, { $0 + $1.1.shape.0 })
            else { throw AddonMismatch(description: "another size at \(at)") }
            let thin = QuantizedLinear(
                weight: weight, bias: nil, scales: scales, biases: biases,
                groupSize: first.groupSize, bits: first.bits, mode: first.mode)
            guard let joined = fuseQuantizedLinearProjections(parts.map(\.1) + [thin], deferredEval: &pending)
            else { throw AddonMismatch(description: "stored another way at \(at)") }
            pending.append(b)
            return Group(
                owner: owner, names: parts.map(\.0), projection: joined,
                addition: ThinAddition(joined: joined.fused, b: b))
        }

        let own = languageModel.model
        let layers = try own.layers.enumerated().map { (i, layer) throws -> Layer in
            guard let mlp = layer.mlp as? Qwen3NextMLP else { throw AddonMismatch(description: "not for this kind of model") }
            var pending: [MLXArray] = []
            let block: (Group, Group)
            if let g = layer.linearAttn {
                guard g.fusedInputProjectionEnabled else { throw AddonMismatch(description: "needs the joined projection") }
                let at = "layers.\(i).linear_attn."
                block = (
                    try group(at + "addon_in", g, [("in_proj_qkv", g.inProjQKV), ("in_proj_z", g.inProjZ),
                                                   ("in_proj_b", g.inProjB), ("in_proj_a", g.inProjA)], pending: &pending),
                    try group(at + "addon_out", g, [("out_proj", g.outProj)], pending: &pending))
            } else if let s = layer.selfAttn {
                let at = "layers.\(i).self_attn."
                block = (
                    try group(at + "addon_in", s, [("q_proj", s.qProj), ("k_proj", s.kProj), ("v_proj", s.vProj)], pending: &pending),
                    try group(at + "addon_out", s, [("o_proj", s.oProj)], pending: &pending))
            } else {
                throw AddonMismatch(description: "not for this kind of model")
            }
            let at = "layers.\(i).mlp."
            let ffn = (
                try group(at + "addon_in", mlp, [("gate_proj", mlp.gateProj), ("up_proj", mlp.upProj)], pending: &pending),
                try group(at + "addon_out", mlp, [("down_proj", mlp.downProj)], pending: &pending))
            return Layer(block: block, mlp: ffn, pending: pending)
        }
        guard used == addon.count else { throw AddonMismatch(description: "\(addon.count - used) more than it should hold") }

        let twin = Qwen35Model(text: languageModel.configuration)
        let other = twin.languageModel.model
        try Group.set(other, [("embed_tokens", own.embedTokens)])
        other.norm.update(parameters: own.norm.parameters())
        if let head = languageModel.lmHead { try Group.set(twin.languageModel, [("lm_head", head)]) }
        for (i, layer) in layers.enumerated() {
            // What each layer's new storage replaces is given back before the next one's is made, so
            // that there are never two copies of the model.
            defer { MLX.Memory.clearCache() }
            try checkedEval(layer.pending)
            let from = own.layers[i], to = other.layers[i]
            try Group.set(to, [("input_layernorm", from.inputLayerNorm), ("post_attention_layernorm", from.postAttentionLayerNorm)])
            try Group.set(to.mlp, try layer.mlp.into.install(as: "addon_in") + layer.mlp.out.install(as: "addon_out"))
            let parts = try layer.block.into.install(as: "addon_in") + layer.block.out.install(as: "addon_out")
            if let g = from.linearAttn, let t = to.linearAttn {
                let joined = layer.block.into.addition.joined, rows = layer.block.into.addition.b.dim(1)
                let plain = QuantizedLinear(
                    weight: joined.weight[..<rows], bias: nil, scales: joined.scales[..<rows],
                    biases: joined.biases.map { $0[..<rows] },
                    groupSize: joined.groupSize, bits: joined.bits, mode: joined.mode)
                plain.freeze()
                try checkedEval(plain.parameters())
                g.useJoined(plain)
                try Group.set(t, parts + [("conv1d", g.conv1d), ("norm", g.norm)])
                try t.update(
                    parameters: ModuleParameters(values: ["dt_bias": .value(g.dtBias), "A_log": .value(g.aLog)]),
                    verify: [.noUnusedKeys])
                t.useJoined(plain)
            } else if let s = from.selfAttn, let t = to.selfAttn {
                try Group.set(t, parts + [("q_norm", s.qNorm), ("k_norm", s.kNorm)])
            }
        }
        twin.train(false)
        withAddon.model = twin
    }
}
