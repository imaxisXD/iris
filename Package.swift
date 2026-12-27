// swift-tools-version: 6.2
import Foundation
import PackageDescription

// The model eval (Sources/IrisEval, evals/, scripts/eval*) stays on the developer's Mac and
// is git-ignored, so its target exists only where the folder does.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent().path
let hasEval = FileManager.default.fileExists(atPath: packageDir + "/Sources/IrisEval")

// llama.cpp as scripts/llama/build-stripped.sh builds it (pinned in scripts/llama/PIN), also
// git-ignored. Where it is, CIrisLlama is the real engine (IRIS_HAVE_LLAMA) and the llama tests
// run against it; where it isn't (CI, a fresh checkout), CIrisLlama is the stub: every model call
// returns IRIS_E_UNAVAILABLE and those tests are skipped. SwiftPM caches this manifest, so after
// adding or removing the folder build with `--manifest-cache none` once.
let llamaLibDir = packageDir + "/Vendor/llama.cpp/b12110/lib"
let hasLlama = FileManager.default.fileExists(atPath: llamaLibDir + "/libllama.dylib")

let package = Package(
    name: "Iris",
    platforms: [.macOS("15.0")],
    products: hasEval ? [.executable(name: "iris-eval", targets: ["IrisEval"])] : [],
    dependencies: [
        // Pinned exactly: these move fast and break APIs between minors. mlx-swift 0.32+ needs
        // Swift tools 6.3 (Xcode 26.4+; built here with Xcode 27.2). mlx-swift-lm is a copy of
        // main at c8dabc63e7018d0b1567b2171f8df5dd8a334a55 (no release yet carries the Gemma 4
        // E-series MTP drafter, #383, and the fix for dropped speculative tokens, #731), with
        // Iris's changes to Gemma 4 for less memory: see Vendor/mlx-swift-lm/IRIS-CHANGES.md.
        .package(path: "Vendor/mlx-swift-lm"),
        // mlx-swift-lm brings it in too; listed here to hold it at this version, and because
        // the engine imports MLX itself (memory limits, arrays).
        .package(url: "https://github.com/ml-explore/mlx-swift", exact: "0.33.0"),
        .package(url: "https://github.com/huggingface/swift-huggingface", exact: "1.0.0"),
        .package(url: "https://github.com/huggingface/swift-transformers", exact: "1.3.5"),
        // swift-transformers brings these two in as well; FlatTokenizer uses them itself. When
        // swift-transformers moves, set them to the versions it resolves to.
        .package(url: "https://github.com/huggingface/swift-jinja.git", exact: "2.5.2"),
        .package(url: "https://github.com/ibireme/yyjson.git", exact: "0.12.0"),
    ],
    targets: [
        // Pure logic: prompts, protection of Slack tokens, word diff, fix guard.
        // No MLX, no AppKit, so it is fast to test.
        .target(name: "IrisCore"),

        // The single model engine (Gemma 4 on MLX).
        .target(
            name: "IrisEngine",
            dependencies: [
                "IrisCore",
                .product(name: "MLX", package: "mlx-swift"),
                .product(name: "MLXNN", package: "mlx-swift"),
                .product(name: "MLXLLM", package: "mlx-swift-lm"),
                .product(name: "MLXVLM", package: "mlx-swift-lm"),
                .product(name: "MLXLMCommon", package: "mlx-swift-lm"),
                .product(name: "HuggingFace", package: "swift-huggingface"),
                .product(name: "Tokenizers", package: "swift-transformers"),
                .product(name: "Jinja", package: "swift-jinja"),
                .product(name: "yyjson", package: "yyjson"),
            ]
        ),

        // The Mac's own dictionaries: whether a draft is English. No MLX, so tests reach it.
        .target(name: "IrisSpelling"),

        // Iris's C ABI over llama.cpp (Sources/CIrisLlama/include/iris_llama.h): pure C99 to
        // Swift, one C++ file behind it, compiled against the pinned headers in llama-include.
        .target(
            name: "CIrisLlama",
            exclude: ["llama-include/LICENSE"],
            cxxSettings: [.headerSearchPath("llama-include"), .unsafeFlags(["-std=c++17"])]
                + (hasLlama ? [.define("IRIS_HAVE_LLAMA", to: "1")] : []),
            linkerSettings: hasLlama
                ? [.unsafeFlags(["-L\(llamaLibDir)", "-Xlinker", "-rpath", "-Xlinker", llamaLibDir]),
                   .linkedLibrary("llama"), .linkedLibrary("ggml"), .linkedLibrary("ggml-base")]
                : []
        ),

        // Windows' engine: llama.cpp in this process (LlamaRuntime), or llama-server as a child
        // process when IRIS_LLAMA_ENGINE=server. No MLX.
        .target(name: "IrisLlama", dependencies: ["IrisCore", "CIrisLlama"]),

        .testTarget(
            name: "IrisCoreTests",
            dependencies: [
                "IrisCore", "IrisSpelling", "IrisEngine",
                .product(name: "MLX", package: "mlx-swift"),
                .product(name: "MLXNN", package: "mlx-swift"),
                .product(name: "MLXLLM", package: "mlx-swift-lm"),
                .product(name: "MLXLMCommon", package: "mlx-swift-lm"),
                .product(name: "MLXVLM", package: "mlx-swift-lm"),
            ]
        ),

        // The in-process llama runtime: the worker, the snapshot store, the shim's ABI. Always
        // runs; the tests that need a real llama.cpp are skipped without one.
        .testTarget(name: "IrisLlamaTests", dependencies: ["IrisLlama", "IrisCore", "CIrisLlama"]),
    ] + (hasEval ? [.executableTarget(name: "IrisEval", dependencies: ["IrisCore", "IrisEngine", "IrisSpelling"])] : []),
    swiftLanguageModes: [.v5]
)
