// swift-tools-version: 6.0
import PackageDescription

// Tear models and properties for Iris's pure Swift rules (`Sources/IrisCore`).
// `Sources/IrisCore` here is a symlink to the real sources, so these run against the shipped code.
//
//   swift build --package-path iris-tear
//   tear test --host iris-tear/.build/debug/iris-tear-host --runs 300      (models)
//   swift test --package-path iris-tear                                    (properties)
let package = Package(
    name: "IrisTear",
    platforms: [.macOS("15.0")],
    dependencies: [
        // Pinned to the commit the installed `tear` CLI (0.3.1) was built from, so tokens replay.
        .package(url: "https://github.com/anomalyco/tear", revision: "3f4b3532778f99844921abcd95fda77709a819b8"),
    ],
    targets: [
        .target(name: "IrisCore", swiftSettings: [.swiftLanguageMode(.v5)]),
        .target(
            name: "IrisTearModels",
            dependencies: ["IrisCore", .product(name: "TearHost", package: "tear")]
        ),
        .executableTarget(
            name: "iris-tear-host",
            dependencies: ["IrisTearModels", .product(name: "TearHost", package: "tear")]
        ),
        .testTarget(
            name: "IrisTearProps",
            dependencies: [
                "IrisCore",
                .product(name: "TearPBT", package: "tear"),
                .product(name: "TearPBTSwiftTesting", package: "tear"),
            ]
        ),
    ]
)
