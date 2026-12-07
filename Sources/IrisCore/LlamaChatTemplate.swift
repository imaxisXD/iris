import Foundation

/// The model families the in-process llama runtime knows how to talk to. Each has its own chat
/// format and its own way of undoing a rejected draft.
public enum LlamaModelFamily: String, Equatable, Sendable, CaseIterable {
    /// Qwen 3.5 (Fast, Tiny): ChatML with an empty `<think>` block, hybrid attention + GDN memory.
    case qwen35
    /// Gemma 4 (Best, Lighter): `<|turn>` format, attention-only memory with a sliding window.
    case gemma4

    /// The `top_k` llama-server used for a sampled answer: its own default of 40 for Qwen (whose
    /// GGUFs carry no sampling settings), and the 64 the Gemma GGUFs carry.
    public var defaultTopK: Int {
        switch self {
        case .qwen35: 40
        case .gemma4: 64
        }
    }
}

/// Renders chat turns into the exact prompt string each model was trained on, with thinking off.
///
/// llama.cpp's C API has no Jinja engine (`llama_chat_apply_template` only knows a fixed list of
/// formats, and neither its `chatml` nor its `gemma` matches these models), so the two formats
/// are written out here and guarded by a hash of the model file's own template: see
/// `verifyTemplateHash`. The strings were checked against llama.cpp b12110's renderer with the
/// Iris model files, `enable_thinking=false`, `add_generation_prompt=true`.
///
/// Covered: system, user and assistant turns in the order Iris sends them (an optional system
/// turn first, the user's turn last). Not covered, because Iris never sends them: tools, media,
/// an assistant turn that carries reasoning, and an assistant turn after the last user turn.
/// One knowing difference: a system turn that is empty after trimming is left out here, where
/// the model files' templates would write an empty system block.
public enum LlamaChatTemplate {
    /// The prompt for `turns`, ending where the model starts its answer.
    ///
    /// Every message is trimmed of leading and trailing whitespace, as both templates do.
    /// Gemma's `<bos>` is not written: tokenizing with `add_special: true` adds it, once.
    public static func render(_ turns: [PromptTurn], family: LlamaModelFamily) -> String {
        var out = ""
        for turn in turns {
            let content = turn.content.trimmingCharacters(in: .whitespacesAndNewlines)
            if turn.role == .system && content.isEmpty { continue }
            switch family {
            case .qwen35:
                out += "<|im_start|>\(turn.role.rawValue)\n\(content)<|im_end|>\n"
            case .gemma4:
                out += "<|turn>\(gemmaRole(turn.role))\n\(content)<turn|>\n"
            }
        }
        return out + generationPrompt(family: family)
    }

    /// What follows the last turn: the start of the model's answer, with thinking closed off.
    public static func generationPrompt(family: LlamaModelFamily) -> String {
        switch family {
        case .qwen35: "<|im_start|>assistant\n<think>\n\n</think>\n\n"
        case .gemma4: "<|turn>model\n"
        }
    }

    private static func gemmaRole(_ role: PromptTurn.Role) -> String {
        switch role {
        case .system: "system"
        case .user: "user"
        case .assistant: "model"
        }
    }

    // MARK: SHA-256

    /// SHA-256 of `bytes`: 32 bytes.
    public static func sha256(_ bytes: [UInt8]) -> [UInt8] {
        IrisSHA256.hash(bytes)
    }

    /// SHA-256 of `data` as 64 lowercase hex characters.
    public static func sha256Hex(_ data: Data) -> String {
        IrisSHA256.hex(IrisSHA256.hash(data))
    }

    /// Whether a model file's chat template is the one these renderers were checked against.
    ///
    /// `digest` is the SHA-256 of the template text the model file carries (all zeros when it
    /// has none). `expectedHex` is the recorded hash for that model, in hex of either case.
    /// With no recorded hash there is nothing to verify against, so the answer is no: a model
    /// whose template nobody checked must not be prompted with these strings.
    public static func verifyTemplateHash(_ digest: [UInt8], expectedHex: String?) -> Bool {
        guard digest.count == IrisSHA256.digestLength, digest.contains(where: { $0 != 0 }) else { return false }
        guard let expectedHex else { return false }
        let expected = expectedHex.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return expected == IrisSHA256.hex(digest)
    }
}
