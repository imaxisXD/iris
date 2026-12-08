import Foundation
import Testing
@testable import IrisCore

@Suite struct LlamaGpuPlanTests {
    static let giB: UInt64 = 1024 * 1024 * 1024

    static func discrete(freeGB: Double, totalGB: Double, name: String = "Vulkan0", desc: String = "RTX 4060") -> LlamaGpuDevice {
        LlamaGpuDevice(
            kind: .discrete,
            vramFreeBytes: UInt64(freeGB * Double(giB)),
            vramTotalBytes: UInt64(totalGB * Double(giB)),
            name: name, description: desc)
    }

    static func integrated(freeGB: Double, totalGB: Double, name: String = "Vulkan0", desc: String = "Intel Iris Xe") -> LlamaGpuDevice {
        LlamaGpuDevice(
            kind: .integrated,
            vramFreeBytes: UInt64(freeGB * Double(giB)),
            vramTotalBytes: UInt64(totalGB * Double(giB)),
            name: name, description: desc)
    }

    @Test func noDeviceOrOffOverrideStaysOnCPU() {
        let none = LlamaGpuPlan.make(
            device: nil, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(!none.usesGPU)
        #expect(none.nGpuLayers == 0)
        #expect(!none.offloadKQV)

        let rtx = Self.discrete(freeGB: 11.0, totalGB: 12.0)
        let off = LlamaGpuPlan.make(
            device: rtx, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 16, lightMode: false, override: .off)
        #expect(!off.usesGPU)
        #expect(!off.offloadKQV)
    }

    @Test func discreteGPUsSizeFullPartialAndFallbackCleanly() {
        // 8 GB discrete GPU (7.5 GB free): Best (4.61 GB), Fast (1.21 GB), Tiny (471 MB) all full offload.
        let rtx8 = Self.discrete(freeGB: 7.5, totalGB: 8.0)
        let best8 = LlamaGpuPlan.make(
            device: rtx8, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(best8.nGpuLayers == -1)
        #expect(best8.offloadKQV)

        // 6 GB discrete GPU (5.4 GB free): Fast full offload; Best without PLE does partial offload,
        // and WITH Gemma 4 host PLE (1.6 GB kept in host RAM) fits ALL 42/42 layers in VRAM!
        let rtx6 = Self.discrete(freeGB: 5.4, totalGB: 6.0)
        let fast6 = LlamaGpuPlan.make(
            device: rtx6, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 300_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(fast6.nGpuLayers == -1)
        #expect(fast6.offloadKQV)
        #expect(!fast6.hostPerLayerEmbd)

        let best6Partial = LlamaGpuPlan.make(
            device: rtx6, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(best6Partial.nGpuLayers > 10 && best6Partial.nGpuLayers < 42)
        #expect(best6Partial.offloadKQV)

        let best6HostPLE = LlamaGpuPlan.make(
            device: rtx6, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, perLayerEmbdBytes: 1_600_000_000,
            systemMemoryGB: 16, lightMode: false)
        #expect(best6HostPLE.nGpuLayers == -1)
        #expect(best6HostPLE.offloadKQV)
        #expect(best6HostPLE.hostPerLayerEmbd)

        // 8 GB discrete GPU (7.5 GB free): Best fits completely on GPU without host PLE!
        let best8PLE = LlamaGpuPlan.make(
            device: rtx8, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, perLayerEmbdBytes: 1_600_000_000,
            systemMemoryGB: 16, lightMode: false)
        #expect(best8PLE.nGpuLayers == -1)
        #expect(!best8PLE.hostPerLayerEmbd)

        // 4 GB discrete GPU on an 8 GB PC with lightMode ON: discrete VRAM doesn't steal system RAM,
        // so Fast still gets full offload!
        let gtx4 = Self.discrete(freeGB: 3.6, totalGB: 4.0)
        let fast4Light = LlamaGpuPlan.make(
            device: gtx4, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(fast4Light.nGpuLayers == -1)
        #expect(fast4Light.offloadKQV)

        // 2 GB discrete GPU (1.5 GB free): Tiny fits fully; Best fits too few layers (<25%) -> CPU.
        let mx2 = Self.discrete(freeGB: 1.5, totalGB: 2.0)
        let tiny2 = LlamaGpuPlan.make(
            device: mx2, modelDownloadBytes: 471_482_240, layerCount: 24,
            kvEstimateBytes: 120_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(tiny2.nGpuLayers == -1)
        let best2 = LlamaGpuPlan.make(
            device: mx2, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, systemMemoryGB: 8, lightMode: false)
        #expect(best2.nGpuLayers == 0)
        #expect(!best2.offloadKQV)
    }

    @Test func integratedGPURespectsLowRAMAndLightMode() {
        let igpu4 = Self.integrated(freeGB: 1.8, totalGB: 2.0)
        // 4 GB PC: never starve system RAM for iGPU.
        let on4GB = LlamaGpuPlan.make(
            device: igpu4, modelDownloadBytes: 471_482_240, layerCount: 24,
            kvEstimateBytes: 120_000_000, systemMemoryGB: 4, lightMode: true)
        #expect(!on4GB.usesGPU)

        // 8 GB PC in light mode: respect "Go easy on this PC" and stay CPU.
        let igpu8 = Self.integrated(freeGB: 3.6, totalGB: 4.0)
        let on8Light = LlamaGpuPlan.make(
            device: igpu8, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(!on8Light.usesGPU)

        // 8 GB PC with light mode explicitly OFF: Fast fits comfortably in iGPU UMA.
        let on8Full = LlamaGpuPlan.make(
            device: igpu8, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 8, lightMode: false)
        #expect(on8Full.nGpuLayers == -1)
        #expect(on8Full.offloadKQV)

        // 16 GB laptop with Iris Xe / Radeon 780M iGPU (8 GB UMA, 7.2 GB free): Fast gets full offload.
        let igpu16 = Self.integrated(freeGB: 7.2, totalGB: 8.0)
        let fast16 = LlamaGpuPlan.make(
            device: igpu16, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 300_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(fast16.nGpuLayers == -1)
        #expect(fast16.offloadKQV)
    }

    @Test func safeModeDisablesAutoGPUButAllowsExplicitForce() {
        let rtx = Self.discrete(freeGB: 8.0, totalGB: 8.0)
        let safe = LlamaGpuPlan.make(
            device: rtx, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 16, lightMode: false,
            safeModeDisabled: true, override: .auto)
        #expect(!safe.usesGPU)

        let forced = LlamaGpuPlan.make(
            device: rtx, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 16, lightMode: false,
            safeModeDisabled: true, override: .force(layers: 12))
        #expect(forced.nGpuLayers == 12)
        #expect(forced.offloadKQV)
    }

    @Test func monotonicInFreeVRAMAndOverflowSafe() {
        // Increasing free VRAM must never reduce offloaded layers (both with and without PLE),
        // and extreme inputs must never trap.
        let total = 16 * Self.giB
        for pleBytes in [Int64(0), Int64(1_600_000_000)] {
            var previousEffective = 0
            for step in stride(from: 0, through: 160, by: 2) {
                let free = UInt64(step) * (Self.giB / 10)
                let dev = LlamaGpuDevice(kind: .discrete, vramFreeBytes: free, vramTotalBytes: total, name: "Vulkan0", description: "GPU")
                let plan = LlamaGpuPlan.make(
                    device: dev, modelDownloadBytes: 4_608_623_680, layerCount: 42,
                    kvEstimateBytes: 380_000_000, perLayerEmbdBytes: pleBytes,
                    systemMemoryGB: 32, lightMode: false)
                let effective = plan.nGpuLayers < 0 ? 43 : plan.nGpuLayers
                #expect(effective >= previousEffective, "non-monotonic at ple=\(pleBytes) step=\(step): \(effective) < \(previousEffective)")
                #expect(plan.offloadKQV == plan.usesGPU)
                if !plan.usesGPU { #expect(!plan.hostPerLayerEmbd) }
                previousEffective = effective
            }
        }

        // Adversarial huge / zero inputs never overflow or underflow.
        for (free, totalBytes, modelBytes, kv, layers) in [
            (UInt64(0), UInt64(0), Int64(0), Int64(0), 0),
            (UInt64(1), UInt64(1), Int64.max, Int64.max, 1),
            (UInt64.max, UInt64.max, Int64.max, Int64.max, 1),
            (UInt64.max, UInt64.max, Int64(1_000_000), Int64(0), 24),
        ] {
            let dev = LlamaGpuDevice(kind: .discrete, vramFreeBytes: free, vramTotalBytes: totalBytes, name: "Vulkan0", description: "GPU")
            let plan = LlamaGpuPlan.make(
                device: dev, modelDownloadBytes: modelBytes, layerCount: layers,
                kvEstimateBytes: kv, systemMemoryGB: 16, lightMode: false)
            #expect(plan.offloadKQV == plan.usesGPU)
        }
    }

    @Test func environmentOverrideParsing() {
        #expect(LlamaGpuOverride.fromEnvironment([:]) == .auto)
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU": "auto"]) == .auto)
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU": "off"]) == .off)
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU": "0"]) == .off)
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU": "CPU"]) == .off)
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU": "on"]) == .force(layers: nil))
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU": "1"]) == .force(layers: nil))
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU": "vulkan:0"]) == .force(layers: nil))
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU_LAYERS": "16"]) == .force(layers: 16))
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU_LAYERS": "-1"]) == .force(layers: nil))
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU_LAYERS": "0"]) == .off)
        // Explicit IRIS_LLAMA_GPU=off beats IRIS_LLAMA_GPU_LAYERS.
        #expect(LlamaGpuOverride.fromEnvironment(["IRIS_LLAMA_GPU": "off", "IRIS_LLAMA_GPU_LAYERS": "16"]) == .off)
    }

    @Test func inPlacePrefixTrimSkipsSnapshotRestoreWhenClean() throws {
        final class FakeTrimSession: LlamaTokenSession {
            let nCtx = 512
            let nVocab = 128
            var nPast = 0
            var isDirty = false
            var isCancelled = false
            let supportsVerify = false
            let supportsPrefixTrim = true
            var trimCalls = 0
            var restoreCalls = 0
            var allowTrim = true
            private let eog: Int32 = 99

            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                text.utf8.map { Int32($0 % 90) + 1 }
            }
            func tokenBytes(_ token: Int32) -> [UInt8] { [UInt8(65)] }
            func isEOG(_ token: Int32) -> Bool { token == eog }
            func isControl(_ token: Int32) -> Bool { false }
            func clear() throws { nPast = 0; isDirty = false }
            func trim(to nKeep: Int) throws -> Bool {
                trimCalls += 1
                guard allowTrim, !isDirty, nKeep <= nPast else { return false }
                nPast = nKeep
                return true
            }
            func restore(snapshot: Data, nPast: Int) throws {
                restoreCalls += 1
                self.nPast = nPast
                isDirty = false
            }
            func snapshot() throws -> Data { Data([1, 2, 3]) }
            func setSampling(temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]) throws {}
            func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
                nPast += tokens.count
                return sampleNext ? 10 : nil
            }
            func step(_ token: Int32) throws -> Int32 {
                nPast += 1
                return eog
            }
            func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) { ([eog], 0) }
        }

        let session = FakeTrimSession()
        let turns = [PromptTurn(.system, "Fix grammar."), PromptTurn(.user, "hello wrld")]
        let plan = try #require(try LlamaPrefixPlanner.plan(turns: turns, family: .gemma4) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let req = LlamaGenerationRequest(turns: turns, family: .gemma4, temperature: 0, maxTokens: 8, cacheKey: "fix:1", pldEnabled: false)

        // First call populates prefix + user tokens.
        var captured: Data?
        let s1 = try LlamaGenerationDriver.generate(
            session: session, request: req, prefixPlan: plan, existingSnapshot: nil,
            reuseInPlacePrefix: false, onCapturedSnapshot: { captured = $0 }, onEvent: { _ in })
        #expect(s1.snapshotCaptured)
        #expect(!s1.prefixTrimmed)
        #expect(captured != nil)

        // Second consecutive call with same prefix reuses KV in place (0 restore calls, 1 trim call).
        let s2 = try LlamaGenerationDriver.generate(
            session: session, request: req, prefixPlan: plan, existingSnapshot: captured,
            reuseInPlacePrefix: true, onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(s2.prefixTrimmed)
        #expect(s2.snapshotHit)
        #expect(session.trimCalls == 1)
        #expect(session.restoreCalls == 0)

        // If trim declines, cleanly falls back to snapshot restore.
        session.allowTrim = false
        let s3 = try LlamaGenerationDriver.generate(
            session: session, request: req, prefixPlan: plan, existingSnapshot: captured,
            reuseInPlacePrefix: true, onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(!s3.prefixTrimmed)
        #expect(s3.snapshotHit)
        #expect(session.trimCalls == 2)
        #expect(session.restoreCalls == 1)
    }
}
