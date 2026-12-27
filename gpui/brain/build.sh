#!/usr/bin/env bash
# Builds the brain (iris-brain) with Xcode's build system: MLX's Metal shaders are only compiled
# by it. The program lands in .build/xcode/Build/Products/Release, beside MLX's shader bundle.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p .build
ROOT="$(cd ../.. && pwd)"
# The programs a first start builds early follow MLX, the models' code and their weights. A list
# that's behind only makes first starts slower, so it stops a release and nothing else.
"$ROOT/scripts/early-programs.py" fresh || [[ -z "${IRIS_RELEASE:-}" ]] || exit 1
# A release names no folder on the Mac that built it (as the Swift app's build does).
PREFIX_FLAGS=()
if [[ -n "${IRIS_RELEASE:-}" ]]; then
  PREFIX_FLAGS=(
    "OTHER_CFLAGS=\$(inherited) -ffile-prefix-map=$ROOT=/iris"
    "OTHER_CPLUSPLUSFLAGS=\$(inherited) -ffile-prefix-map=$ROOT=/iris"
    "OTHER_SWIFT_FLAGS=\$(inherited) -file-prefix-map $ROOT=/iris"
  )
fi
xcodebuild -scheme IrisBrain -configuration Release -destination 'platform=macOS,arch=arm64' \
  -derivedDataPath .build/xcode -skipMacroValidation -skipPackagePluginValidation \
  GCC_OPTIMIZATION_LEVEL=3 SWIFT_OPTIMIZATION_LEVEL=-O SWIFT_COMPILATION_MODE=wholemodule \
  CLANG_COVERAGE_MAPPING=NO CLANG_ENABLE_CODE_COVERAGE=NO ${PREFIX_FLAGS[@]+"${PREFIX_FLAGS[@]}"} build > .build/build.log 2>&1 || {
    grep -E "error:" .build/build.log | head -20
    echo "Build failed. Full log: gpui/brain/.build/build.log"; exit 1; }
cp early-programs.txt .build/xcode/Build/Products/Release/
echo "✓ $(pwd)/.build/xcode/Build/Products/Release/iris-brain"
