// swift-tools-version: 6.2
import PackageDescription

// The brain of the GPUI app on the Mac: the Swift app's own engine (Gemma on MLX) and its
// rewriter (prompts, protecting names and links, the fix guard, spelling and language
// checks), compiled from the same sources (`Sources/IrisCore` etc. are links to the app's)
// into one helper program the GPUI app talks to over stdin and stdout (IrisBrain/main.swift).
// The dependencies are the app's own: its copy of mlx-swift-lm (Vendor/, with Iris's changes
// to Gemma 4 for less memory) and the same pinned versions of the rest.
let package = Package(
    name: "IrisBrain",
    platforms: [.macOS("15.0")],
    products: [.executable(name: "iris-brain", targets: ["IrisBrain"])],
    dependencies: [
        .package(path: "../../Vendor/mlx-swift-lm"),
        .package(url: "https://github.com/ml-explore/mlx-swift", exact: "0.33.0"),
        .package(url: "https://github.com/huggingface/swift-huggingface", exact: "1.0.0"),
        .package(url: "https://github.com/huggingface/swift-transformers", exact: "1.3.5"),
        // swift-transformers brings these two in as well; FlatTokenizer uses them itself. When
        // swift-transformers moves, set them to the versions it resolves to.
        .package(url: "https://github.com/huggingface/swift-jinja.git", exact: "2.5.2"),
        .package(url: "https://github.com/ibireme/yyjson.git", exact: "0.12.0"),
    ],
    targets: [
        .target(name: "IrisCore"),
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
        .target(name: "IrisSpelling"),
        // Iris's C ABI over llama.cpp (`Sources/CIrisLlama`), always in stub mode here: the Mac's
        // brain runs MLX, so it links no llama.cpp at all (no IRIS_HAVE_LLAMA, no libllama; check
        // with `nm iris-brain | grep llama_`). Every model call in it returns IRIS_E_UNAVAILABLE.
        // Windows' brain is built from its own manifest (gpui/windows/build-brain.ps1).
        .target(
            name: "CIrisLlama",
            exclude: ["llama-include/LICENSE"],
            cxxSettings: [.headerSearchPath("llama-include"), .unsafeFlags(["-std=c++17"])]
        ),
        // Windows' engine (llama.cpp in process). Built here too, so a debug brain can try it on a
        // Mac (IRIS_ENGINE=llama, with IRIS_LLAMA_ENGINE=server for llama-server, since this
        // brain's llama.cpp is a stub); a release brain never runs it (`Engines.swift`).
        .target(name: "IrisLlama", dependencies: ["IrisCore", "CIrisLlama"]),
        .executableTarget(name: "IrisBrain", dependencies: ["IrisCore", "IrisEngine", "IrisSpelling", "IrisLlama"]),
    ],
    swiftLanguageModes: [.v5]
)
