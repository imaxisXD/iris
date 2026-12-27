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
        // 8 GB discrete GPU (7.5 GB free): Best (4.61 GB), Fast (1.21 GB), Tiny (471 MB) all full offload + 4 slots.
        let rtx8 = Self.discrete(freeGB: 7.5, totalGB: 8.0)
        let best8 = LlamaGpuPlan.make(
            device: rtx8, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(best8.nGpuLayers == -1)
        #expect(best8.offloadKQV)
        #expect(best8.prefixSlots == LlamaGpuPlan.maxPrefixSlots)

        // 6 GB discrete GPU (5.4 GB free): Fast full offload + 4 slots; Best without PLE does partial offload (0 slots),
        // and WITH Gemma 4 host PLE (1.6 GB kept in host RAM) fits ALL 42/42 layers + 4 slots in VRAM!
        let rtx6 = Self.discrete(freeGB: 5.4, totalGB: 6.0)
        let fast6 = LlamaGpuPlan.make(
            device: rtx6, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 300_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(fast6.nGpuLayers == -1)
        #expect(fast6.offloadKQV)
        #expect(!fast6.hostPerLayerEmbd)
        #expect(fast6.prefixSlots == LlamaGpuPlan.maxPrefixSlots)

        let best6Partial = LlamaGpuPlan.make(
            device: rtx6, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(best6Partial.nGpuLayers > 10 && best6Partial.nGpuLayers < 42)
        #expect(best6Partial.offloadKQV)
        #expect(best6Partial.prefixSlots == 0)

        let best6HostPLE = LlamaGpuPlan.make(
            device: rtx6, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, perLayerEmbdBytes: 1_600_000_000,
            systemMemoryGB: 16, lightMode: false)
        #expect(best6HostPLE.nGpuLayers == -1)
        #expect(best6HostPLE.offloadKQV)
        #expect(best6HostPLE.hostPerLayerEmbd)
        #expect(best6HostPLE.prefixSlots == LlamaGpuPlan.maxPrefixSlots)

        // 8 GB discrete GPU (7.5 GB free): Best always keeps 1.6 GB PLE on host RAM (saves VRAM +
        // PCIe upload with zero compute penalty), getting full offload + all 6 prefix slots!
        let best8PLE = LlamaGpuPlan.make(
            device: rtx8, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 115_000_000, perLayerEmbdBytes: 1_600_000_000,
            perSlotBytes: 48_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(best8PLE.nGpuLayers == -1)
        #expect(best8PLE.hostPerLayerEmbd)
        #expect(best8PLE.prefixSlots == LlamaGpuPlan.maxPrefixSlots)

        // 4 GB discrete GPU (3.8 GB free, 3.3 GB usable): Best with host PLE + Q8_0@2048 KV (~115 MB)
        // fits all 42 transformer layers (or high partial offload when tighter) instead of crawling on CPU.
        let rtx4Full = Self.discrete(freeGB: 3.9, totalGB: 4.0)
        let best4Full = LlamaGpuPlan.make(
            device: rtx4Full, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 115_000_000, perLayerEmbdBytes: 1_600_000_000,
            perSlotBytes: 48_000_000, systemMemoryGB: 16, lightMode: false)
        #expect(best4Full.nGpuLayers == -1)
        #expect(best4Full.hostPerLayerEmbd)

        // 4 GB discrete GPU on an 8 GB PC with lightMode ON: discrete VRAM doesn't steal system RAM,
        // so Fast still gets full offload + 4 slots!
        let gtx4 = Self.discrete(freeGB: 3.6, totalGB: 4.0)
        let fast4Light = LlamaGpuPlan.make(
            device: gtx4, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(fast4Light.nGpuLayers == -1)
        #expect(fast4Light.offloadKQV)
        #expect(fast4Light.prefixSlots == LlamaGpuPlan.maxPrefixSlots)

        // 2 GB discrete GPU (1.5 GB free): Tiny fits fully but spare VRAM < 512 MB reserve -> 0 slots;
        // Best fits too few layers (<25%) -> CPU (0 slots).
        let mx2 = Self.discrete(freeGB: 1.5, totalGB: 2.0)
        let tiny2 = LlamaGpuPlan.make(
            device: mx2, modelDownloadBytes: 471_482_240, layerCount: 24,
            kvEstimateBytes: 120_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(tiny2.nGpuLayers == -1)
        #expect(tiny2.prefixSlots == 0)
        let best2 = LlamaGpuPlan.make(
            device: mx2, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, systemMemoryGB: 8, lightMode: false)
        #expect(best2.nGpuLayers == 0)
        #expect(!best2.offloadKQV)
        #expect(best2.prefixSlots == 0)
    }

    @Test func integratedGPURespectsLowRAMAndLightMode() {
        let igpu4 = Self.integrated(freeGB: 1.8, totalGB: 2.0)
        // 4 GB PC: never starve system RAM for iGPU.
        let on4GB = LlamaGpuPlan.make(
            device: igpu4, modelDownloadBytes: 471_482_240, layerCount: 24,
            kvEstimateBytes: 120_000_000, systemMemoryGB: 4, lightMode: true)
        #expect(!on4GB.usesGPU)

        // 8 GB PC in light mode: compact models (Tiny 471 MB, Fast 1.2 GB) fit comfortably inside
        // iGPU UMA while usableVRAM still reserves 4 GB system RAM for Windows; larger models
        // (Lighter / Best) stay on CPU in light mode to avoid UMA pressure.
        let igpu8 = Self.integrated(freeGB: 3.6, totalGB: 4.0)
        let fast8Light = LlamaGpuPlan.make(
            device: igpu8, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(fast8Light.nGpuLayers == -1)
        #expect(fast8Light.offloadKQV)

        let tiny8Light = LlamaGpuPlan.make(
            device: igpu8, modelDownloadBytes: 471_482_240, layerCount: 24,
            kvEstimateBytes: 120_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(tiny8Light.nGpuLayers == -1)
        #expect(tiny8Light.offloadKQV)

        let lighter8Light = LlamaGpuPlan.make(
            device: igpu8, modelDownloadBytes: 2_810_565_568, layerCount: 35,
            kvEstimateBytes: 300_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(!lighter8Light.usesGPU)

        // 8 GB PC in light mode with tight free VRAM (1.2 GB usable < Fast 1.6 GB required): stays CPU.
        let igpu8Tight = Self.integrated(freeGB: 2.0, totalGB: 4.0)
        let fast8Tight = LlamaGpuPlan.make(
            device: igpu8Tight, modelDownloadBytes: 1_212_055_424, layerCount: 24,
            kvEstimateBytes: 180_000_000, systemMemoryGB: 8, lightMode: true)
        #expect(!fast8Tight.usesGPU)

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
            var previousSlots = 0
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
                if !plan.usesGPU {
                    #expect(!plan.hostPerLayerEmbd)
                    #expect(plan.prefixSlots == 0)
                }
                #expect(plan.prefixSlots >= previousSlots, "non-monotonic slots at ple=\(pleBytes) step=\(step): \(plan.prefixSlots) < \(previousSlots)")
                previousSlots = plan.prefixSlots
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

        // Prefix slot override parsing & planner integration.
        #expect(LlamaGpuOverride.prefixSlotsFromEnvironment([:]) == nil)
        #expect(LlamaGpuOverride.prefixSlotsFromEnvironment(["IRIS_LLAMA_PREFIX_SLOTS": "0"]) == 0)
        #expect(LlamaGpuOverride.prefixSlotsFromEnvironment(["IRIS_LLAMA_PREFIX_SLOTS": "3"]) == 3)
        #expect(LlamaGpuOverride.prefixSlotsFromEnvironment(["IRIS_LLAMA_PREFIX_SLOTS": "99"]) == 16)
        #expect(LlamaGpuOverride.prefixSlotsFromEnvironment(["IRIS_LLAMA_PREFIX_SLOTS": "-4"]) == 0)
        #expect(LlamaGpuOverride.prefixSlotsFromEnvironment(["IRIS_LLAMA_PREFIX_SLOTS": "abc"]) == nil)

        let rtx8 = Self.discrete(freeGB: 7.5, totalGB: 8.0)
        let disabledSlots = LlamaGpuPlan.make(
            device: rtx8, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, systemMemoryGB: 16, lightMode: false,
            prefixSlotsOverride: 0)
        #expect(disabledSlots.usesGPU)
        #expect(disabledSlots.prefixSlots == 0)
        let cappedSlots = LlamaGpuPlan.make(
            device: rtx8, modelDownloadBytes: 4_608_623_680, layerCount: 42,
            kvEstimateBytes: 380_000_000, systemMemoryGB: 16, lightMode: false,
            prefixSlotsOverride: 2)
        #expect(cappedSlots.prefixSlots == 2)
    }

    @Test func prefixSlotTableTracksLRUAndEvictionDeterministically() {
        var empty = LlamaPrefixSlotTable(capacity: 0)
        #expect(!empty.hasFreeSlot)
        #expect(empty.allocateSlot(for: "fix") == nil)
        #expect(empty.slot(for: "fix", nPast: 10) == nil)

        var table = LlamaPrefixSlotTable(capacity: 3)
        #expect(table.hasFreeSlot)

        let s1 = table.allocateSlot(for: "fix")
        #expect(s1 == 1)
        table.record(key: "fix", slot: 1, nPast: 50)

        let s2 = table.allocateSlot(for: "pro")
        #expect(s2 == 2)
        table.record(key: "pro", slot: 2, nPast: 60)

        let s3 = table.allocateSlot(for: "friendly")
        #expect(s3 == 3)
        table.record(key: "friendly", slot: 3, nPast: 55)
        #expect(!table.hasFreeSlot)

        // Wrong nPast never matches; right nPast hits and touches LRU timestamp on "fix".
        #expect(table.slot(for: "fix", nPast: 99) == nil)
        #expect(table.slot(for: "fix", nPast: 50) == 1)

        // "pro" (slot 2) is now the least recently used, so "shorter" evicts slot 2 (not slot 1).
        #expect(table.allocateSlot(for: "shorter") == 2)
        table.record(key: "shorter", slot: 2, nPast: 48)
        #expect(table.slot(for: "pro", nPast: 60) == nil)
        #expect(table.slot(for: "fix", nPast: 50) == 1)
        #expect(table.slot(for: "shorter", nPast: 48) == 2)
        #expect(table.slot(for: "friendly", nPast: 55) == 3)

        table.invalidate(slot: 3)
        #expect(table.hasFreeSlot)
        #expect(table.allocateSlot(for: "warm") == 3)

        table.clear()
        #expect(table.count == 0)
        #expect(table.allocateSlot(for: "fix") == 1)
    }

    @Test func persistentPrefixSlotsEnableZeroUploadToneSwitching() throws {
        final class FakeSlotSession: LlamaTokenSession {
            let nCtx = 512
            let nVocab = 128
            var nPast = 0
            var isDirty = false
            var isCancelled = false
            let supportsVerify = false
            let supportsPrefixTrim = false
            let prefixSlotCount = 2
            var slotSaveCalls = 0
            var slotLoadCalls = 0
            var restoreCalls = 0
            var allowSlotLoad = true
            var savedSlots: [Int: Int] = [:]
            private let eog: Int32 = 99

            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                text.utf8.map { Int32($0 % 90) + 1 }
            }
            func tokenBytes(_ token: Int32) -> [UInt8] { [UInt8(65)] }
            func isEOG(_ token: Int32) -> Bool { token == eog }
            func isControl(_ token: Int32) -> Bool { false }
            func clear() throws { nPast = 0; isDirty = false }
            func savePrefixSlot(_ slot: Int) -> Bool {
                slotSaveCalls += 1
                guard slot >= 1, slot <= prefixSlotCount, !isDirty, nPast > 0 else { return false }
                savedSlots[slot] = nPast
                return true
            }
            func loadPrefixSlot(_ slot: Int, nPast expected: Int) -> Bool {
                slotLoadCalls += 1
                guard allowSlotLoad, savedSlots[slot] == expected else { return false }
                nPast = expected
                isDirty = false
                return true
            }
            func clearPrefixSlot(_ slot: Int) { savedSlots.removeValue(forKey: slot) }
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

        let session = FakeSlotSession()
        var table = LlamaPrefixSlotTable(capacity: session.prefixSlotCount)

        let fixTurns = [PromptTurn(.system, "Fix grammar."), PromptTurn(.user, "hello wrld")]
        let proTurns = [PromptTurn(.system, "Rewrite professionally."), PromptTurn(.user, "hello wrld")]
        let fixPlan = try #require(try LlamaPrefixPlanner.plan(turns: fixTurns, family: .qwen35) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let proPlan = try #require(try LlamaPrefixPlanner.plan(turns: proTurns, family: .qwen35) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        })

        // 1. Fresh Fix prefill captures snapshot AND pins into VRAM slot 1.
        var fixSnap: Data?
        let s1 = try LlamaGenerationDriver.generate(
            session: session,
            request: LlamaGenerationRequest(turns: fixTurns, family: .qwen35, temperature: 0, maxTokens: 8, cacheKey: "fix:1", pldEnabled: false),
            prefixPlan: fixPlan, existingSnapshot: nil,
            residentPrefixSlot: table.slot(for: "fix", nPast: fixPlan.prefixTokens.count),
            onPrefixReady: {
                if let slot = table.allocateSlot(for: "fix"), session.savePrefixSlot(slot) {
                    table.record(key: "fix", slot: slot, nPast: fixPlan.prefixTokens.count)
                }
            },
            onCapturedSnapshot: { fixSnap = $0 }, onEvent: { _ in })
        #expect(s1.snapshotCaptured)
        #expect(!s1.prefixSlotHit)
        #expect(session.slotSaveCalls == 1)
        #expect(fixSnap != nil)

        // 2. Switching to Professional (existing disk snapshot) restores AND pins into VRAM slot 2.
        let s2 = try LlamaGenerationDriver.generate(
            session: session,
            request: LlamaGenerationRequest(turns: proTurns, family: .qwen35, temperature: 0, maxTokens: 8, cacheKey: "pro:1", pldEnabled: false),
            prefixPlan: proPlan, existingSnapshot: Data([9, 9]),
            residentPrefixSlot: table.slot(for: "pro", nPast: proPlan.prefixTokens.count),
            onPrefixReady: {
                if let slot = table.allocateSlot(for: "pro"), session.savePrefixSlot(slot) {
                    table.record(key: "pro", slot: slot, nPast: proPlan.prefixTokens.count)
                }
            },
            onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(s2.snapshotHit)
        #expect(!s2.prefixSlotHit)
        #expect(session.restoreCalls == 1)
        #expect(session.slotSaveCalls == 2)

        // 3. Switching back to Fix hits VRAM slot 1 directly with ZERO snapshot restore!
        let s3 = try LlamaGenerationDriver.generate(
            session: session,
            request: LlamaGenerationRequest(turns: fixTurns, family: .qwen35, temperature: 0, maxTokens: 8, cacheKey: "fix:1", pldEnabled: false),
            prefixPlan: fixPlan, existingSnapshot: fixSnap,
            residentPrefixSlot: table.slot(for: "fix", nPast: fixPlan.prefixTokens.count),
            onPrefixReady: nil, onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(s3.prefixSlotHit)
        #expect(s3.snapshotHit)
        #expect(session.slotLoadCalls == 1)
        #expect(session.restoreCalls == 1)

        // 4. Switching back to Professional hits VRAM slot 2 directly with ZERO snapshot restore!
        let s4 = try LlamaGenerationDriver.generate(
            session: session,
            request: LlamaGenerationRequest(turns: proTurns, family: .qwen35, temperature: 0, maxTokens: 8, cacheKey: "pro:1", pldEnabled: false),
            prefixPlan: proPlan, existingSnapshot: Data([9, 9]),
            residentPrefixSlot: table.slot(for: "pro", nPast: proPlan.prefixTokens.count),
            onPrefixReady: nil, onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(s4.prefixSlotHit)
        #expect(session.slotLoadCalls == 2)
        #expect(session.restoreCalls == 1)

        // 5. If slot load declines, falls back cleanly to snapshot restore.
        session.allowSlotLoad = false
        let s5 = try LlamaGenerationDriver.generate(
            session: session,
            request: LlamaGenerationRequest(turns: fixTurns, family: .qwen35, temperature: 0, maxTokens: 8, cacheKey: "fix:1", pldEnabled: false),
            prefixPlan: fixPlan, existingSnapshot: fixSnap,
            residentPrefixSlot: table.slot(for: "fix", nPast: fixPlan.prefixTokens.count),
            onPrefixReady: nil, onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(!s5.prefixSlotHit)
        #expect(s5.snapshotHit)
        #expect(session.restoreCalls == 2)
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

    @Test func cpuPrefixSlotsAreMonotonicAndFitLowRamPCs() {
        let tinyBytes: Int64 = 900_000_000
        let fastBytes: Int64 = 1_600_000_000
        let bestBytes: Int64 = 5_500_000_000

        // 4 GB PC: Tiny keeps Fix resident (1 slot = ~21 MB); Best stays at 0.
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 4, lightMode: true, modelBytes: tinyBytes, family: .qwen35) == 1)
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 4, lightMode: true, modelBytes: bestBytes, family: .gemma4) == 0)

        // 8 GB PC: Tiny keeps 4 slots (~84 MB) even in light mode; Fast keeps 2 in light mode, 4 otherwise.
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 8, lightMode: true, modelBytes: tinyBytes, family: .qwen35) == 4)
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 8, lightMode: true, modelBytes: fastBytes, family: .qwen35) == 2)
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 8, lightMode: false, modelBytes: fastBytes, family: .qwen35) == 4)
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 8, lightMode: true, modelBytes: bestBytes, family: .gemma4) == 0)

        // 16 GB PC: full 6 slots when light mode is off; 4 for Tiny / 2 for Fast when light mode is on.
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 16, lightMode: false, modelBytes: fastBytes, family: .qwen35) == 6)
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 16, lightMode: true, modelBytes: fastBytes, family: .qwen35) == 2)
        #expect(LlamaContextPlan.cpuPrefixSlots(memoryGB: 16, lightMode: true, modelBytes: tinyBytes, family: .qwen35) == 4)

        // Monotonicity in RAM and non-increasing in lightMode across all tiers.
        for family in LlamaModelFamily.allCases {
            for modelBytes in [tinyBytes, fastBytes, 2_900_000_000, bestBytes] {
                for light in [false, true] {
                    var prev = 0
                    for mem in [2, 4, 6, 8, 12, 16, 32] {
                        let slots = LlamaContextPlan.cpuPrefixSlots(
                            memoryGB: mem, lightMode: light, modelBytes: modelBytes, family: family)
                        #expect(slots >= prev && slots <= LlamaGpuPlan.maxPrefixSlots)
                        let lightSlots = LlamaContextPlan.cpuPrefixSlots(
                            memoryGB: mem, lightMode: true, modelBytes: modelBytes, family: family)
                        let fullSlots = LlamaContextPlan.cpuPrefixSlots(
                            memoryGB: mem, lightMode: false, modelBytes: modelBytes, family: family)
                        #expect(lightSlots <= fullSlots)
                        prev = slots
                    }
                }
            }
        }
    }

    @Test func dynamicRepackUpgradesCompactX86WhenFreeRAMAllows() {
        let fastDownload: Int64 = 1_212_055_424
        let bestDownload: Int64 = 4_608_623_680

        // 8 GB x86 PC with 2.5 GB or 4.2 GB free RAM: Fast upgrades to repacked SIMD weights
        // (~700 MB private delta over mmap + 800 MB headroom).
        #expect(LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 8, availableMemoryBytes: 4_200_000_000,
            modelDownloadBytes: fastDownload, isARM64: false))
        #expect(LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 8, availableMemoryBytes: 2_500_000_000,
            modelDownloadBytes: fastDownload, isARM64: false))

        // 8 GB x86 PC under heavy memory pressure (1.5 GB free): Fast stays --no-repack.
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 8, availableMemoryBytes: 1_500_000_000,
            modelDownloadBytes: fastDownload, isARM64: false))

        // Never enables under x64 emulation on ARM, for multi-GB Gemma 4 models, or when avail is unknown.
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 8, availableMemoryBytes: 6_000_000_000,
            modelDownloadBytes: fastDownload, isARM64: true))
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 8, availableMemoryBytes: 6_000_000_000,
            modelDownloadBytes: bestDownload, isARM64: false))
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 8, availableMemoryBytes: nil,
            modelDownloadBytes: fastDownload, isARM64: false))

        // Never downgrades an already-enabled baseRepack.
        #expect(LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: true, memoryGB: 8, availableMemoryBytes: 1_000_000_000,
            modelDownloadBytes: fastDownload, isARM64: false))
    }

    @Test func fourGBPCsRepackTinyOnlyWhenEnoughRAMIsFree() {
        let tinyDownload: Int64 = 471_482_240
        let fastDownload: Int64 = 1_212_055_424
        let need = UInt64(tinyDownload) + LlamaContextPlan.lowMemoryRepackFreeHeadroomBytes

        // A 4 GB PC with little else open (about 1.6 GB free or more): Tiny repacks, on either
        // side of the line exactly.
        #expect(need == 1_571_482_240)
        #expect(LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 4, availableMemoryBytes: 1_900_000_000,
            modelDownloadBytes: tinyDownload, isARM64: false))
        #expect(LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 4, availableMemoryBytes: need,
            modelDownloadBytes: tinyDownload, isARM64: false))
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 4, availableMemoryBytes: need - 1,
            modelDownloadBytes: tinyDownload, isARM64: false))

        // The same PC already short of memory (a browser open): the plain weights stay.
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 4, availableMemoryBytes: 1_200_000_000,
            modelDownloadBytes: tinyDownload, isARM64: false))

        // Nothing larger than Tiny, however much is free; never without a reading of free RAM;
        // never under x64 emulation on ARM.
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 4, availableMemoryBytes: 3_800_000_000,
            modelDownloadBytes: fastDownload, isARM64: false))
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 4, availableMemoryBytes: nil,
            modelDownloadBytes: tinyDownload, isARM64: false))
        #expect(!LlamaContextPlan.shouldEnableDynamicRepack(
            baseRepack: false, memoryGB: 4, availableMemoryBytes: 3_800_000_000,
            modelDownloadBytes: tinyDownload, isARM64: true))

        // The 4 GB budget itself is unchanged: one slot, small cache, no repack by default.
        let budget = LlamaBudget.forMachine(memoryGB: 4, lightMode: true, allowLightRepack: true, isARM64: false)
        #expect(budget.noRepack && budget.slots == 1 && budget.cacheRamMB == 64)
    }

    @Test func promptLookupProposesMidDraftWhenMaxDraftIsFourOnCPU() {
        // Regression test: `adaptiveMaxDraft` returns `minDraft = 4` on most Windows CPUs.
        // Previously `minAvail = 5` made mid-draft PLD mathematically impossible whenever `maxDraft == 4`.
        let src: [Int32] = Array(100 ..< 130)
        var matcher = PromptLookupMatcher(sourceTokens: src, maxDraft: 4)
        // Token 0 didn't match draft start (e.g. capitalization fix "hey" -> "Hey"), then 3 verbatim tokens match.
        matcher.recordEmitted(999)
        matcher.recordSingleStep()
        for tok in [Int32(101), 102, 103] {
            matcher.recordEmitted(tok)
            matcher.recordSingleStep()
        }
        let proposal = matcher.propose(maxCount: 4)
        #expect(proposal?.drafts == [104, 105, 106, 107])
        #expect(proposal?.matchEnd == 4)

        // After a full 4/4 hit, 1-gram continuation resumes immediately after a single-token typo fix.
        for tok in [Int32(104), 105, 106, 107, 888] { matcher.recordEmitted(tok) }
        matcher.recordVerifyResult(accepted: 4, drafted: 4, matchEnd: 4)
        matcher.recordEmitted(109) // next token after the single-token fix at index 8 (token 108)
        matcher.recordSingleStep()
        let resumed = matcher.propose(maxCount: 4)
        #expect(resumed?.drafts == [110, 111, 112, 113])
    }

    @Test func tokenZeroCleanStopSkipsTrailingStepAndKeepsSessionClean() throws {
        final class FakeCheckmarkSession: LlamaTokenSession {
            let nCtx = 512
            let nVocab = 128
            var nPast = 0
            var isDirty = false
            var isCancelled = false
            let supportsVerify = true
            let supportsPrefixTrim = true
            var stepCalls = 0
            var trimCalls = 0
            let checkTok: Int32 = 77
            var controlChecks = 0
            let eog: Int32 = 99

            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                text.utf8.map { Int32($0 % 70) + 1 }
            }
            func tokenBytes(_ token: Int32) -> [UInt8] {
                token == checkTok ? Array("✓".utf8) : [UInt8(65)]
            }
            func isEOG(_ token: Int32) -> Bool { token == eog }
            func isControl(_ token: Int32) -> Bool { controlChecks += 1; return false }
            func clear() throws { nPast = 0; isDirty = false }
            func trim(to nKeep: Int) throws -> Bool {
                trimCalls += 1
                guard !isDirty, nKeep <= nPast else { return false }
                nPast = nKeep
                return true
            }
            func restore(snapshot: Data, nPast: Int) throws { self.nPast = nPast; isDirty = false }
            func snapshot() throws -> Data { Data([1, 2]) }
            func setSampling(temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]) throws {}
            func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
                nPast += tokens.count
                return sampleNext ? checkTok : nil
            }
            func step(_ token: Int32) throws -> Int32 {
                stepCalls += 1
                nPast += 1
                return eog
            }
            func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) { ([eog], 0) }
        }

        let session = FakeCheckmarkSession()
        let turns = [PromptTurn(.system, "Fix grammar."), PromptTurn(.user, "<message>\nLooks clean.\n</message>")]
        let plan = try #require(try LlamaPrefixPlanner.plan(turns: turns, family: .gemma4) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let req = LlamaGenerationRequest(
            turns: turns, family: .gemma4, temperature: 0, maxTokens: 32,
            cacheKey: "fix-v2:1", stopOnFirstTokenId: Int(session.checkTok), pldEnabled: true)

        var output = ""
        let s1 = try LlamaGenerationDriver.generate(
            session: session, request: req, prefixPlan: plan, existingSnapshot: nil,
            onCapturedSnapshot: nil, onEvent: { if case .text(let t) = $0 { output += t } })
        #expect(output == "✓")
        #expect(s1.emittedTokens == 1)
        #expect(session.controlChecks == 0)
        #expect(session.stepCalls == 0)
        #expect(!session.isDirty)

        // Because the session stayed clean, the very next check trims in place with zero restore.
        var output2 = ""
        let s2 = try LlamaGenerationDriver.generate(
            session: session, request: req, prefixPlan: plan, existingSnapshot: nil,
            reuseInPlacePrefix: true, onCapturedSnapshot: nil,
            onEvent: { if case .text(let t) = $0 { output2 += t } })
        #expect(output2 == "✓")
        #expect(s2.prefixTrimmed)
        #expect(session.trimCalls == 1)
        #expect(session.stepCalls == 0)
    }

    @Test func lazySnapshotLoadSkippedOnSlotHitAndDeferredWhenPinned() throws {
        final class FakeLazySession: LlamaTokenSession {
            let nCtx = 512
            let nVocab = 128
            var nPast = 0
            var isDirty = false
            var isCancelled = false
            let supportsVerify = false
            let supportsPrefixTrim = false
            let prefixSlotCount = 1
            var snapshotCalls = 0
            var savedSlots: [Int: Int] = [:]
            let eog: Int32 = 99

            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                text.utf8.map { Int32($0 % 90) + 1 }
            }
            func tokenBytes(_ token: Int32) -> [UInt8] { [65] }
            func isEOG(_ token: Int32) -> Bool { token == eog }
            func isControl(_ token: Int32) -> Bool { false }
            func clear() throws { nPast = 0; isDirty = false }
            func savePrefixSlot(_ slot: Int) -> Bool { savedSlots[slot] = nPast; return true }
            func loadPrefixSlot(_ slot: Int, nPast expected: Int) -> Bool {
                guard savedSlots[slot] == expected else { return false }
                nPast = expected
                return true
            }
            func restore(snapshot: Data, nPast: Int) throws { self.nPast = nPast }
            func snapshot() throws -> Data { snapshotCalls += 1; return Data([7, 8]) }
            func setSampling(temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]) throws {}
            func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
                nPast += tokens.count
                return sampleNext ? eog : nil
            }
            func step(_ token: Int32) throws -> Int32 { eog }
            func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) { ([eog], 0) }
        }

        let session = FakeLazySession()
        let turns = [PromptTurn(.system, "Rewrite professionally."), PromptTurn(.user, "hello")]
        let plan = try #require(try LlamaPrefixPlanner.plan(turns: turns, family: .qwen35) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let req = LlamaGenerationRequest(turns: turns, family: .qwen35, temperature: 0, maxTokens: 8, cacheKey: "pro:1", pldEnabled: false)

        // Cold miss: pinPrefix succeeds -> synchronous snapshot() is skipped (deferred off hot TTFT path).
        var loadCalls = 0
        var captured: Data?
        let s1 = try LlamaGenerationDriver.generate(
            session: session, request: req, prefixPlan: plan, existingSnapshot: nil,
            loadSnapshot: { loadCalls += 1; return nil },
            pinPrefix: { session.savePrefixSlot(1) },
            onCapturedSnapshot: { captured = $0 }, onEvent: { _ in })
        #expect(loadCalls == 1)
        #expect(session.snapshotCalls == 0)
        #expect(captured == nil)
        #expect(!s1.snapshotCaptured)

        // Warm slot hit: loadSnapshot closure is NEVER called (zero disk I/O / SHA-256).
        let s2 = try LlamaGenerationDriver.generate(
            session: session, request: req, prefixPlan: plan, existingSnapshot: nil,
            loadSnapshot: { loadCalls += 1; return Data([1, 2]) },
            residentPrefixSlot: 1,
            onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(s2.prefixSlotHit)
        #expect(loadCalls == 1)

        // The only slot belongs to Professional. The other tone must be captured before
        // reading the user's message and restored without replacing that slot.
        let friendly = [PromptTurn(.system, "Make this friendly."), PromptTurn(.user, "private message")]
        let otherPlan = try #require(try LlamaPrefixPlanner.plan(turns: friendly, family: .qwen35) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let other = LlamaGenerationRequest(
            turns: friendly, family: .qwen35, temperature: 0, maxTokens: 8, cacheKey: "friendly:1", pldEnabled: false)
        let cold = try LlamaGenerationDriver.generate(
            session: session, request: other, prefixPlan: otherPlan, existingSnapshot: nil,
            pinPrefix: { false }, onCapturedSnapshot: { blob in
                #expect(session.nPast == otherPlan.prefixTokens.count)
                captured = blob
            }, onEvent: { _ in })
        #expect(cold.snapshotCaptured)
        let warm = try LlamaGenerationDriver.generate(
            session: session, request: other, prefixPlan: otherPlan, existingSnapshot: captured,
            pinPrefix: { false }, onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(warm.snapshotHit)
        #expect(session.snapshotCalls == 1)
        #expect(session.savedSlots == [1: plan.prefixTokens.count])
    }

    /// A tone read for the first time is saved although a resident slot took it, even when the person
    /// steps on before the first word: the slot is gone two tones later. Never before the words,
    /// which would wait for it, and once.
    @Test func aPinnedPrefixIsSavedOnceRightAfterTheFirstWords() throws {
        final class Session: LlamaTokenSession, @unchecked Sendable {
            let nCtx = 2048, nVocab = 1000, eog: Int32 = 99
            var nPast = 0, isDirty = false, isCancelled = false
            let supportsVerify = false
            let prefixSlotCount = 1
            var cancelAfterPrefix = false, slotTaken = true
            var log: [String] = []
            var words: [Int32] = [65, 66, 67]
            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                Array(text.utf8).map { Int32($0) }
            }
            func isEOG(_ token: Int32) -> Bool { token == eog }
            func isControl(_ token: Int32) -> Bool { false }
            func tokenBytes(_ token: Int32) -> [UInt8] { [UInt8(token)] }
            func clear() throws { nPast = 0; isDirty = false }
            func savePrefixSlot(_ slot: Int) -> Bool { log.append("pin \(nPast)"); return slotTaken }
            func loadPrefixSlot(_ slot: Int, nPast: Int) -> Bool { false }
            func restore(snapshot: Data, nPast: Int) throws { self.nPast = nPast }
            func snapshot() throws -> Data { log.append("snapshot \(nPast)"); return Data([7]) }
            func setSampling(temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]) throws {}
            func next() -> Int32 { words.isEmpty ? eog : words.removeFirst() }
            func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
                if sampleNext, cancelAfterPrefix { isCancelled = true; throw LlamaSessionError.cancelled }
                nPast += tokens.count
                return sampleNext ? next() : nil
            }
            func step(_ token: Int32) throws -> Int32 { next() }
            func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) { ([eog], 0) }
        }
        let turns = [PromptTurn(.system, "Make this friendly."), PromptTurn(.user, "private words")]
        let planner = Session()
        let plan = try #require(try LlamaPrefixPlanner.plan(turns: turns, family: .qwen35) {
            try planner.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let request = LlamaGenerationRequest(
            turns: turns, family: .qwen35, temperature: 0, maxTokens: 8, cacheKey: "friendly:1", pldEnabled: false)
        let fixed = plan.prefixTokens.count
        func run(_ session: Session) throws {
            _ = try LlamaGenerationDriver.generate(
                session: session, request: request, prefixPlan: plan, existingSnapshot: nil,
                pinPrefix: { session.savePrefixSlot(1) }, savePinned: { session.log.append("save") },
                onCapturedSnapshot: { _ in }, onEvent: { if case .text(let s) = $0 { session.log.append(s) } })
        }

        let whole = Session()
        try run(whole)
        #expect(whole.log == ["pin \(fixed)", "A", "save", "B", "C"])

        let cancelled = Session()
        cancelled.cancelAfterPrefix = true
        #expect(throws: LlamaSessionError.cancelled) { try run(cancelled) }
        #expect(cancelled.log == ["pin \(fixed)", "save"])

        // No slot took it: copied out before the draft is read, as it always was.
        let noSlot = Session()
        noSlot.slotTaken = false
        try run(noSlot)
        #expect(noSlot.log == ["pin \(fixed)", "snapshot \(fixed)", "A", "B", "C"])
    }

    @Test func tonePLDRunsWithCircuitBreakerAndRespectsCPUvsGPUPolicy() throws {
        // Policy check: all built-in + custom tones enabled on CPU & GPU; translate/custom-fix/plain off.
        #expect(LlamaGenerationDriver.isTonePLDCacheKey("funny:1", allowAllTones: false))
        #expect(LlamaGenerationDriver.isTonePLDCacheKey("concise:1", allowAllTones: false))
        #expect(LlamaGenerationDriver.isTonePLDCacheKey("professional:1", allowAllTones: false))
        #expect(LlamaGenerationDriver.isTonePLDCacheKey("friendly:1", allowAllTones: false))
        #expect(LlamaGenerationDriver.isTonePLDCacheKey("clearer:1", allowAllTones: false))
        #expect(LlamaGenerationDriver.isTonePLDCacheKey("custom-warm:1", allowAllTones: false))
        #expect(LlamaGenerationDriver.isTonePLDCacheKey("other:1", allowAllTones: true))
        #expect(!LlamaGenerationDriver.isTonePLDCacheKey("translate:es", allowAllTones: true))
        #expect(!LlamaGenerationDriver.isTonePLDCacheKey("custom-fix:1", allowAllTones: true))
        #expect(!LlamaGenerationDriver.isTonePLDCacheKey("plain:1", allowAllTones: true))

        // Sliding-window cooldown & AIMD recovery test:
        // 1) A short creative rewrite with 0% acceptance pauses after 3 rounds (32-token cooldown).
        // 2) A long rewrite whose opener diverges (3 bad rounds -> 32-token cooldown) RECOVERS on
        //    the verbatim body and ramps AIMD draft size from 4 -> 8 -> 16+ on GPU.
        final class FakeToneSession: LlamaTokenSession {
            let nCtx = 512
            let nVocab = 250
            var nPast = 0
            var isDirty = false
            var isCancelled = false
            let supportsVerify = true
            let eog: Int32 = 249
            var stepIdx = 0
            var verifyDraftLengths: [Int] = []
            let draftToks: [Int32]
            let targetOutputs: [Int32]

            init(draftToks: [Int32], targetOutputs: [Int32]) {
                self.draftToks = draftToks
                self.targetOutputs = targetOutputs
            }

            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                if text.contains("USER_DRAFT") {
                    return Array(1 ... 20) + draftToks + [21, 22]
                }
                let tag: Int32 = text.contains("alpha") ? 240 : 241
                return Array(1 ... 20) + [tag] + [21, 22]
            }
            func tokenBytes(_ token: Int32) -> [UInt8] { [65] }
            func isEOG(_ token: Int32) -> Bool { token == eog }
            func isControl(_ token: Int32) -> Bool { false }
            func clear() throws { nPast = 0; isDirty = false }
            func restore(snapshot: Data, nPast: Int) throws { self.nPast = nPast }
            func snapshot() throws -> Data { Data([1]) }
            func setSampling(temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]) throws {}
            func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
                nPast += tokens.count
                guard sampleNext else { return nil }
                return nextTok()
            }
            func nextTok() -> Int32 {
                defer { stepIdx += 1 }
                return stepIdx < targetOutputs.count ? targetOutputs[stepIdx] : eog
            }
            func step(_ token: Int32) throws -> Int32 {
                nPast += 1
                return nextTok()
            }
            func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) {
                verifyDraftLengths.append(drafts.count)
                var targets: [Int32] = []
                var accepted = 0
                for d in drafts {
                    let t = nextTok()
                    targets.append(t)
                    if t == d {
                        accepted += 1
                    } else {
                        nPast += accepted + 1
                        return (targets, accepted)
                    }
                }
                targets.append(nextTok())
                nPast += accepted + 1
                return (targets, accepted)
            }
        }

        // Case 1: short 0%-accept rewrite pauses after 3 rounds.
        let draft = Array(Int32(40) ..< Int32(70))
        let shortOutputs: [Int32] = [
            40, 200, 201, 202,
            41, 42, 43, 203, 204, 205,
            44, 45, 46, 206, 207, 208,
            47, 48, 49, 209, 210,
        ]
        let shortSession = FakeToneSession(draftToks: draft, targetOutputs: shortOutputs)
        let turns = [PromptTurn(.system, "Rewrite professionally."), PromptTurn(.user, "USER_DRAFT")]
        let plan = try #require(try LlamaPrefixPlanner.plan(turns: turns, family: .gemma4) {
            try shortSession.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let shortReq = LlamaGenerationRequest(
            turns: turns, family: .gemma4, temperature: 0, maxTokens: 40,
            cacheKey: "professional:1", allowAllTonesPLD: true, usingGPU: true, pldEnabled: true, maxDraft: 24)
        let shortStats = try LlamaGenerationDriver.generate(
            session: shortSession, request: shortReq, prefixPlan: plan, existingSnapshot: nil,
            onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(shortStats.pldRounds == 3)
        #expect(shortStats.pldAccepted == 0)
        #expect(shortStats.pldPassthroughReason == "low_accept_cooldown")
        #expect(shortSession.verifyDraftLengths == [4, 4, 4])

        // Case 2: long rewrite with 3 early misses -> 32-token cooldown -> recovers on verbatim body & ramps AIMD!
        let longDraft = Array(Int32(40) ..< Int32(140))
        let longOutputs: [Int32] =
            [40, 200, 201, 202, 41, 42, 43, 203, 204, 205, 44, 45, 46, 206] // 3 misses -> 32-tok pause
            + Array(repeating: Int32(215), count: 34)                       // creative intro during pause
            + Array(Int32(70) ..< Int32(130))                               // verbatim body (60 tokens!)
        let longSession = FakeToneSession(draftToks: longDraft, targetOutputs: longOutputs)
        let longPlan = try #require(try LlamaPrefixPlanner.plan(turns: turns, family: .gemma4) {
            try longSession.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        let gpuReq = LlamaGenerationRequest(
            turns: turns, family: .gemma4, temperature: 0, maxTokens: 140,
            cacheKey: "friendly:1", allowAllTonesPLD: true, usingGPU: true, pldEnabled: true, maxDraft: 24)
        let gpuStats = try LlamaGenerationDriver.generate(
            session: longSession, request: gpuReq, prefixPlan: longPlan, existingSnapshot: nil,
            onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(gpuStats.pldRounds > 3)
        #expect(gpuStats.pldAccepted >= 40)
        #expect(gpuStats.pldPassthroughReason == nil)
        // AIMD started at 4 and ramped up past 8 (to 16+) on full accepts!
        #expect((longSession.verifyDraftLengths.max() ?? 0) >= 16)

        // Case 3: CPU tone PLD also runs on `professional:` with conservative cap (<= 12).
        let cpuSession = FakeToneSession(draftToks: longDraft, targetOutputs: longOutputs)
        let cpuReq = LlamaGenerationRequest(
            turns: turns, family: .qwen35, temperature: 0, maxTokens: 140,
            cacheKey: "professional:1", allowAllTonesPLD: true, usingGPU: false, pldEnabled: true, maxDraft: 24)
        let cpuStats = try LlamaGenerationDriver.generate(
            session: cpuSession, request: cpuReq, prefixPlan: longPlan, existingSnapshot: nil,
            onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(cpuStats.pldAccepted >= 40)
        #expect((cpuSession.verifyDraftLengths.max() ?? 0) <= LlamaGenerationDriver.tonePLDCpuMaxDraft)
    }

    @Test func steppedDynamicContextSizingAndPrePrefillExpansionTrigger() throws {
        // Stepped sizing: 2048 -> 4096 -> 6144.
        #expect(LlamaContextPlan.nextContextTokens(current: 2048, maxContext: 6144, required: 1800) == nil)
        #expect(LlamaContextPlan.nextContextTokens(current: 2048, maxContext: 6144, required: 2048) == nil)
        #expect(LlamaContextPlan.nextContextTokens(current: 2048, maxContext: 6144, required: 2800) == 4096)
        #expect(LlamaContextPlan.nextContextTokens(current: 2048, maxContext: 6144, required: 4096) == 4096)
        #expect(LlamaContextPlan.nextContextTokens(current: 2048, maxContext: 6144, required: 4500) == 6144)
        #expect(LlamaContextPlan.nextContextTokens(current: 4096, maxContext: 6144, required: 4500) == 6144)
        #expect(LlamaContextPlan.nextContextTokens(current: 6144, maxContext: 6144, required: 7000) == nil)

        // Verify LlamaGenerationDriver throws `.contextNeedsExpansion` BEFORE prefill when
        // `prompt + maxTokens > 2048` and `maxExpandableNCtx == 6144` (eliminating silent truncation).
        final class CountingSession: LlamaTokenSession {
            let nCtx = 2048
            let nVocab = 128
            var nPast = 0
            var isDirty = false
            var isCancelled = false
            let supportsVerify = true
            var prefillCalls = 0
            let promptLen: Int
            init(promptLen: Int) { self.promptLen = promptLen }
            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                Array(repeating: 7, count: promptLen)
            }
            func tokenBytes(_ token: Int32) -> [UInt8] { [65] }
            func isEOG(_ token: Int32) -> Bool { token == 99 }
            func isControl(_ token: Int32) -> Bool { false }
            func clear() throws { nPast = 0 }
            func restore(snapshot: Data, nPast: Int) throws { self.nPast = nPast }
            func snapshot() throws -> Data { Data([1]) }
            func setSampling(temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]) throws {}
            func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
                prefillCalls += 1
                nPast += tokens.count
                return sampleNext ? 99 : nil
            }
            func step(_ token: Int32) throws -> Int32 { 99 }
            func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) { ([99], 0) }
        }

        // 1,400 prompt tokens + 1,400 maxTokens = 2,800 > 2,048 -> must request expansion BEFORE prefill!
        let session = CountingSession(promptLen: 1400)
        let req = LlamaGenerationRequest(
            turns: [PromptTurn(.user, "long draft")], family: .qwen35, temperature: 0, maxTokens: 1400,
            maxExpandableNCtx: 6144)
        var emittedEvents = 0
        #expect(throws: LlamaSessionError.contextNeedsExpansion(requiredTokens: 2800)) {
            _ = try LlamaGenerationDriver.generate(
                session: session, request: req, prefixPlan: nil, existingSnapshot: nil,
                onCapturedSnapshot: nil, onEvent: { _ in emittedEvents += 1 })
        }
        #expect(session.prefillCalls == 0)
        #expect(emittedEvents == 0)
    }

    @Test func effectiveUBatchAndExpandedContextSlotsRespectDiscreteVsIntegratedGPU() {
        // Discrete GPU: 512; Integrated GPU: 256 (Qwen 3.5) / 128 (Gemma 4); CPU: baseUBatch.
        #expect(LlamaContextPlan.effectiveUBatch(baseUBatch: 256, nCtx: 2048, usingGPU: true, gpuKind: .discrete, family: .qwen35) == 512)
        #expect(LlamaContextPlan.effectiveUBatch(baseUBatch: 128, nCtx: 2048, usingGPU: true, gpuKind: .discrete, family: .gemma4) == 512)
        #expect(LlamaContextPlan.effectiveUBatch(baseUBatch: 256, nCtx: 2048, usingGPU: true, gpuKind: .integrated, family: .qwen35) == 256)
        #expect(LlamaContextPlan.effectiveUBatch(baseUBatch: 128, nCtx: 2048, usingGPU: true, gpuKind: .integrated, family: .gemma4) == 128)
        #expect(LlamaContextPlan.effectiveUBatch(baseUBatch: 256, nCtx: 2048, usingGPU: false, gpuKind: .none, family: .qwen35) == 256)

        // Expanded-context VRAM slot planning does NOT double-count resident model weights.
        // 8 GB dGPU with 4.0 GB free after model load & old session free, expanding Gemma 4 swaFull to 4096 (~320 MB KV):
        let dgpu8 = LlamaGpuDevice(
            kind: .discrete, vramFreeBytes: 4 * 1024 * 1024 * 1024, vramTotalBytes: 8 * 1024 * 1024 * 1024,
            name: "Vulkan0", description: "RTX 4060")
        let dgpuSlots = LlamaGpuPlan.prefixSlotsForExpandedContext(
            device: dgpu8, expandedKvBytes: 320_000_000, perSlotBytes: 48_000_000,
            priorSlots: 6, systemMemoryGB: 16)
        #expect(dgpuSlots == 6)

        // Tight 4 GB dGPU with only 1.1 GB free after model load: gracefully drops slots instead of OOMing.
        let dgpu4Tight = LlamaGpuDevice(
            kind: .discrete, vramFreeBytes: 1_100_000_000, vramTotalBytes: 4 * 1024 * 1024 * 1024,
            name: "Vulkan0", description: "GTX 1650")
        let tightSlots = LlamaGpuPlan.prefixSlotsForExpandedContext(
            device: dgpu4Tight, expandedKvBytes: 460_000_000, perSlotBytes: 48_000_000,
            priorSlots: 6, systemMemoryGB: 16)
        #expect(tightSlots == 0)
    }

    @Test func backgroundPrefillChunkLimitSplitsPromptAndStopsBetweenChunks() throws {
        final class ChunkTrackingSession: LlamaTokenSession {
            let nCtx = 2048
            let nVocab = 128
            var nPast = 0
            var isDirty = false
            var isCancelled = false
            let supportsVerify = true
            var chunkSizes: [Int] = []
            var cancelAfterChunk: Int?
            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                Array(repeating: 5, count: 300)
            }
            func tokenBytes(_ token: Int32) -> [UInt8] { [65] }
            func isEOG(_ token: Int32) -> Bool { token == 99 }
            func isControl(_ token: Int32) -> Bool { false }
            func clear() throws { nPast = 0 }
            func restore(snapshot: Data, nPast: Int) throws { self.nPast = nPast }
            func snapshot() throws -> Data { Data([1]) }
            func setSampling(temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]) throws {}
            func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
                chunkSizes.append(tokens.count)
                nPast += tokens.count
                if let limit = cancelAfterChunk, chunkSizes.count >= limit {
                    isCancelled = true
                }
                return sampleNext ? 99 : nil
            }
            func step(_ token: Int32) throws -> Int32 { 99 }
            func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) { ([99], 0) }
        }

        let s1 = ChunkTrackingSession()
        let req = LlamaGenerationRequest(
            turns: [PromptTurn(.user, "draft")], family: .qwen35, temperature: 0, maxTokens: 32,
            prefillChunkLimit: 128)
        _ = try LlamaGenerationDriver.generate(
            session: s1, request: req, prefixPlan: nil, existingSnapshot: nil,
            onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(s1.chunkSizes == [128, 128, 44])

        // Cancellation after chunk 1 stops immediately before chunk 2!
        let s2 = ChunkTrackingSession()
        s2.cancelAfterChunk = 1
        #expect(throws: LlamaSessionError.cancelled) {
            _ = try LlamaGenerationDriver.generate(
                session: s2, request: req, prefixPlan: nil, existingSnapshot: nil,
                onCapturedSnapshot: nil, onEvent: { _ in })
        }
        #expect(s2.chunkSizes == [128])
    }

    @Test func cpuExpandedContextSlotsStepDownMonotonicallyUnderFreeRamPressure() {
        let kv6144Fast: Int64 = 180_000_000
        let slotFast: Int64 = 32_000_000
        let headroom = LlamaContextPlan.cpuExpandedContextHeadroomBytes // 512 MiB

        // Ample free RAM -> keeps all prior slots (4).
        let ample = headroom + UInt64(kv6144Fast) + UInt64(4 * slotFast) + 100_000_000
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: ample, expandedKvBytes: kv6144Fast, perSlotBytes: slotFast,
            priorSlots: 4, memoryGB: 8, lightMode: false) == 4)

        // Medium free RAM (enough for 2 slots, not 4) -> proactively steps 4 -> 2 BEFORE allocation!
        let medium = headroom + UInt64(kv6144Fast) + UInt64(2 * slotFast) + 10_000_000
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: medium, expandedKvBytes: kv6144Fast, perSlotBytes: slotFast,
            priorSlots: 4, memoryGB: 8, lightMode: false) == 2)

        // Tight free RAM (cannot safely fit 2 slots + headroom) -> steps down to 0 BEFORE allocation!
        let tight = headroom + UInt64(kv6144Fast) + UInt64(slotFast)
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: tight, expandedKvBytes: kv6144Fast, perSlotBytes: slotFast,
            priorSlots: 4, memoryGB: 8, lightMode: false) == 0)

        // 4 GB PC with Tiny (priorSlots = 1): keeps 1 if headroom + KV + 1 slot fits, else 0.
        let kv6144Tiny: Int64 = 120_000_000
        let slotTiny: Int64 = 24_000_000
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: headroom + UInt64(kv6144Tiny) + UInt64(slotTiny),
            expandedKvBytes: kv6144Tiny, perSlotBytes: slotTiny,
            priorSlots: 1, memoryGB: 4, lightMode: true) == 1)
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: headroom + UInt64(kv6144Tiny),
            expandedKvBytes: kv6144Tiny, perSlotBytes: slotTiny,
            priorSlots: 1, memoryGB: 4, lightMode: true) == 0)

        // Unknown free RAM (nil): conservative tier fallback by total RAM & lightMode.
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: nil, expandedKvBytes: kv6144Tiny, perSlotBytes: slotTiny,
            priorSlots: 1, memoryGB: 4, lightMode: true) == 0)
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: nil, expandedKvBytes: kv6144Fast, perSlotBytes: slotFast,
            priorSlots: 4, memoryGB: 8, lightMode: true) == 0)
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: nil, expandedKvBytes: kv6144Fast, perSlotBytes: slotFast,
            priorSlots: 4, memoryGB: 8, lightMode: false) == 2)
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: nil, expandedKvBytes: kv6144Fast, perSlotBytes: slotFast,
            priorSlots: 6, memoryGB: 16, lightMode: false) == 6)

        // Explicit override honored when priorSlots > 0; 0 priorSlots stays 0.
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: 0, expandedKvBytes: kv6144Fast, perSlotBytes: slotFast,
            priorSlots: 4, memoryGB: 8, prefixSlotsOverride: 3) == 3)
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: ample, expandedKvBytes: kv6144Fast, perSlotBytes: slotFast,
            priorSlots: 0, memoryGB: 8) == 0)

        // Monotonicity sweep + overflow safety.
        var prev = 0
        for mb in stride(from: 0, through: 2048, by: 32) {
            let slots = LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
                availableMemoryBytes: UInt64(mb) * 1024 * 1024,
                expandedKvBytes: 460_000_000, perSlotBytes: 48_000_000,
                priorSlots: 6, memoryGB: 8, lightMode: false)
            #expect(slots >= prev && slots <= 6)
            prev = slots
        }
        #expect(LlamaContextPlan.cpuPrefixSlotsForExpandedContext(
            availableMemoryBytes: UInt64.max, expandedKvBytes: Int64.max, perSlotBytes: Int64.max,
            priorSlots: 6, memoryGB: 16) == 0)
    }

    @Test func idleShrinkPolicyAndExplicitModeKindRouting() throws {
        #expect(LlamaContextPlan.defaultIdleShrinkDelay == .seconds(45))
        #expect(!LlamaContextPlan.shouldShrinkContext(activeNCtx: 2048, initialNCtx: 2048))
        #expect(LlamaContextPlan.shouldShrinkContext(activeNCtx: 4096, initialNCtx: 2048))
        #expect(LlamaContextPlan.shouldShrinkContext(activeNCtx: 6144, initialNCtx: 2048))

        // Explicit `modeKind` drives PLD routing without parsing `cacheKey` string prefixes.
        final class ModeRoutingSession: LlamaTokenSession {
            let nCtx = 512
            let nVocab = 250
            var nPast = 0
            var isDirty = false
            var isCancelled = false
            let supportsVerify = true
            let eog: Int32 = 249
            let draftToks: [Int32] = Array(40 ..< 60)
            var idx = 0
            func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
                if text.contains("USER_DRAFT") {
                    return Array(1 ... 20) + draftToks + [21, 22]
                }
                let tag: Int32 = text.contains("alpha") ? 240 : 241
                return Array(1 ... 20) + [tag, 21, 22]
            }
            func tokenBytes(_ token: Int32) -> [UInt8] { [65] }
            func isEOG(_ token: Int32) -> Bool { token == eog }
            func isControl(_ token: Int32) -> Bool { false }
            func clear() throws { nPast = 0 }
            func restore(snapshot: Data, nPast: Int) throws { self.nPast = nPast }
            func snapshot() throws -> Data { Data([1]) }
            func setSampling(temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]) throws {}
            func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
                nPast += tokens.count
                guard sampleNext else { return nil }
                defer { idx += 1 }
                return idx < draftToks.count ? draftToks[idx] : eog
            }
            func step(_ token: Int32) throws -> Int32 {
                nPast += 1
                defer { idx += 1 }
                return idx < draftToks.count ? draftToks[idx] : eog
            }
            func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) {
                var targets: [Int32] = []
                var accepted = 0
                for d in drafts {
                    let t = idx < draftToks.count ? draftToks[idx] : eog
                    idx += 1
                    targets.append(t)
                    if t == d { accepted += 1 } else { nPast += accepted + 1; return (targets, accepted) }
                }
                let extra = idx < draftToks.count ? draftToks[idx] : eog
                idx += 1
                targets.append(extra)
                nPast += accepted + 1
                return (targets, accepted)
            }
        }

        let turns = [PromptTurn(.system, "System."), PromptTurn(.user, "USER_DRAFT")]
        let sFix = ModeRoutingSession()
        let plan = try #require(try LlamaPrefixPlanner.plan(turns: turns, family: .gemma4) {
            try sFix.tokenize($0, addSpecial: true, parseSpecial: true)
        })
        // Opaque key with explicit `.editFix` still runs full Fix PLD!
        let fixStats = try LlamaGenerationDriver.generate(
            session: sFix,
            request: LlamaGenerationRequest(
                turns: turns, family: .gemma4, temperature: 0, maxTokens: 32,
                cacheKey: "opaque-key", modeKind: .editFix, pldEnabled: true),
            prefixPlan: plan, existingSnapshot: nil, onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(fixStats.pldRounds > 0)
        #expect(fixStats.pldAccepted > 0)

        // Tone-looking key with explicit `.translate` skips PLD!
        let sTr = ModeRoutingSession()
        let trStats = try LlamaGenerationDriver.generate(
            session: sTr,
            request: LlamaGenerationRequest(
                turns: turns, family: .gemma4, temperature: 0, maxTokens: 32,
                cacheKey: "professional:1", modeKind: .translate, pldEnabled: true),
            prefixPlan: plan, existingSnapshot: nil, onCapturedSnapshot: nil, onEvent: { _ in })
        #expect(trStats.pldRounds == 0)
        #expect(trStats.pldPassthroughReason == "not_fix")
    }
}
