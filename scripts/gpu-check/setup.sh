#!/usr/bin/env bash
# On the box (Linux x64): llama.cpp as pinned with its Vulkan backend, a model file, and this tree's
# brain built against them. Everything lands in $CACHE and is reused; prints where the brain is.
#   setup.sh parts: libs | model <tiny|fast> | brain | all
set -euo pipefail
CACHE=${IRIS_GPU_CACHE:-$HOME/.cache/iris-gpu-check}
TREE=$(cd "$(dirname "$0")/../.." && pwd)
pin() { grep -E "^$1=" "$TREE/scripts/llama/PIN" | head -n 1 | cut -d= -f2-; }
TAG=$(pin LLAMA_TAG); LIB=$CACHE/llama-$TAG
SHA=$(pin LINUX_VULKAN_X64_SHA256)
mkdir -p "$CACHE/gguf"

libs() {
  [ -f "$LIB/libggml-vulkan.so" ] && return 0
  local z="$CACHE/llama-$TAG.tgz"
  curl -fsSL -o "$z" "https://github.com/ggml-org/llama.cpp/releases/download/$TAG/llama-$TAG-bin-ubuntu-vulkan-x64.tar.gz"
  echo "$SHA  $z" | sha256sum -c - >/dev/null
  tar -xzf "$z" -C "$CACHE"; rm -f "$z"
}
model() { python3 "$TREE/scripts/gpu-check/model.py" "$TREE/Sources/IrisLlama/LlamaEngine.swift" "$1" "$CACHE/gguf"; }
brain() {
  export PATH="$HOME/.local/share/swift-6.3.3/usr/bin:$PATH"
  local src=$CACHE/src
  mkdir -p "$src/Sources" "$src/gpui/brain/Sources"
  for d in Sources/IrisCore Sources/IrisLlama Sources/CIrisLlama gpui/brain/Sources/IrisBrain; do
    mkdir -p "$src/$d"; rsync -a --checksum --delete "$TREE/$d/" "$src/$d/"
  done
  cat > "$src/Package.swift.new" <<P
// swift-tools-version: 6.2
import PackageDescription
let package = Package(
    name: "IrisBrainLinux",
    products: [.executable(name: "iris-brain", targets: ["IrisBrain"])],
    targets: [
        .target(name: "IrisCore"),
        .target(
            name: "CIrisLlama", exclude: ["llama-include/LICENSE"],
            cxxSettings: [.headerSearchPath("llama-include"), .define("IRIS_HAVE_LLAMA", to: "1"),
                          .define("IRIS_GGML_DL", to: "1"), .unsafeFlags(["-std=c++17", "-O3", "-g"])],
            linkerSettings: [.unsafeFlags(["-L$LIB", "-Xlinker", "-rpath", "-Xlinker", "$LIB"]),
                             .linkedLibrary("llama"), .linkedLibrary("ggml"), .linkedLibrary("ggml-base")]),
        .target(name: "IrisLlama", dependencies: ["IrisCore", "CIrisLlama"]),
        .executableTarget(name: "IrisBrain", dependencies: ["IrisCore", "IrisLlama", "CIrisLlama"],
                          path: "gpui/brain/Sources/IrisBrain"),
    ],
    swiftLanguageModes: [.v5]
)
P
  cmp -s "$src/Package.swift.new" "$src/Package.swift" || cp "$src/Package.swift.new" "$src/Package.swift"
  rm -f "$src/Package.swift.new"
  (cd "$src" && swift build -c release --product iris-brain > "$CACHE/build.log" 2>&1) || {
    grep -E "error:" "$CACHE/build.log" | head -n 30; tail -n 5 "$CACHE/build.log"; return 1; }
  cp "$src/.build/release/iris-brain" "$LIB/iris-brain.new" && mv -f "$LIB/iris-brain.new" "$LIB/iris-brain"  # one may be running
  echo "brain: $LIB/iris-brain"
}
case "${1:-all}" in
  libs) libs ;;
  model) model "${2:-tiny}" ;;
  brain) libs; brain ;;
  all) libs; model "${2:-tiny}"; brain ;;
esac
