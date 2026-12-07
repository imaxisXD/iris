#!/usr/bin/env bash
# Builds llama.cpp at the pinned commit (scripts/llama/PIN) as a small, CPU-only set of macOS
# dylibs for CIrisLlama's real backend in development and tests: libllama, libggml,
# libggml-base and libggml-cpu, nothing else (no server, common, tools, tests, examples, mtmd,
# Metal, BLAS, OpenMP, RPC or HTTP). The shipped Mac brain never links these (its llama path is
# DEBUG only); Windows uses gpui/windows/fetch-llama.ps1 (upstream's prebuilt DLLs) or
# gpui/windows/build-llama.ps1.
#
#   scripts/llama/build-stripped.sh [--src <llama.cpp checkout at LLAMA_COMMIT>]
#                                   [--out <dir>]          (default Vendor/llama.cpp/<LLAMA_TAG>)
#                                   [--arm-arch auto|portable|<-march value>]
#                                   [--jobs N] [--keep-work]
#
# Output (git-ignored):
#   <out>/lib/      libllama*.dylib libggml*.dylib, stripped (strip -x), install names
#                   @rpath/<name>, one LC_RPATH @loader_path, ad-hoc signed
#   <out>/include/  llama.h ggml.h ggml-alloc.h ggml-backend.h ggml-cpu.h ggml-opt.h gguf.h
#   <out>/LICENSE   llama.cpp's MIT licence
#   <out>/BUILD-INFO  commit, flags, sizes
#
# --arm-arch: the CPU backend is compiled for one ARM level (no runtime dispatch on the Mac).
#   auto      (default) this Mac's: armv8.6-a+dotprod+i8mm when it has i8mm (M2 and later;
#             upstream's apple_m2_m3 variant), else armv8.2-a+dotprod (M1; apple_m1)
#   portable  armv8.2-a+dotprod: runs on every Apple Silicon Mac, slower Q8/Q4 matmuls
#   IRIS_LLAMA_ARM_ARCH in the environment does the same as the flag.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PIN_FILE="$ROOT/scripts/llama/PIN"
PINNED_HEADERS_DIR="$ROOT/Sources/CIrisLlama/llama-include"

die() { echo "build-stripped: $*" >&2; exit 1; }

# PIN is key=value, read as data (never sourced).
pin() {
  local key=$1 line
  line="$(grep -E "^${key}=" "$PIN_FILE" | head -n 1)" || die "PIN has no $key"
  printf '%s' "${line#*=}"
}

# The PIN key for a pinned file: HEADER_SHA256_ + its name with every character other than
# A-Z a-z 0-9 turned into _ (llama.h -> HEADER_SHA256_llama_h).
header_key() { printf 'HEADER_SHA256_%s' "$(printf '%s' "$1" | tr -c 'A-Za-z0-9' '_')"; }

sha256() { shasum -a 256 "$1" | awk '{print $1}'; }

[[ "$(uname -s)" == Darwin ]] || die "macOS only (Windows: gpui/windows/fetch-llama.ps1 or build-llama.ps1)"
[[ "$(uname -m)" == arm64 ]] || die "Apple Silicon only (Iris's Mac build is arm64)"
for tool in git cmake ninja strip install_name_tool otool codesign shasum; do
  command -v "$tool" >/dev/null || die "needs $tool (cmake and ninja: brew install cmake ninja)"
done

LLAMA_TAG="$(pin LLAMA_TAG)"
LLAMA_COMMIT="$(pin LLAMA_COMMIT)"
[[ "$LLAMA_COMMIT" =~ ^[0-9a-f]{40}$ ]] || die "LLAMA_COMMIT is not a full SHA-1: $LLAMA_COMMIT"

SRC=""
OUT="$ROOT/Vendor/llama.cpp/$LLAMA_TAG"
ARM_ARCH="${IRIS_LLAMA_ARM_ARCH:-auto}"
JOBS="$(sysctl -n hw.perflevel0.physicalcpu 2>/dev/null || sysctl -n hw.ncpu)"
KEEP_WORK=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --src) SRC="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    --arm-arch) ARM_ARCH="$2"; shift 2 ;;
    --jobs) JOBS="$2"; shift 2 ;;
    --keep-work) KEEP_WORK=1; shift ;;
    -h|--help) sed -n '2,29p' "$0"; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

case "$ARM_ARCH" in
  auto)
    if [[ "$(sysctl -n hw.optional.arm.FEAT_I8MM 2>/dev/null || echo 0)" == 1 ]]; then
      ARM_ARCH="armv8.6-a+dotprod+i8mm"
    else
      ARM_ARCH="armv8.2-a+dotprod"
    fi ;;
  portable) ARM_ARCH="armv8.2-a+dotprod" ;;
esac
[[ "$ARM_ARCH" =~ ^armv[0-9][0-9a-z.+-]*$ ]] || die "--arm-arch must be auto, portable or an -march value like armv8.2-a+dotprod"

# The output directory is replaced whole: only ever one we made (it has BUILD-INFO) or none.
if [[ -e "$OUT" && ! -f "$OUT/BUILD-INFO" ]] && [[ -n "$(ls -A "$OUT" 2>/dev/null)" ]]; then
  die "$OUT exists and wasn't made by this script (no BUILD-INFO); move it away first"
fi

# No trailing slash from $TMPDIR: the compiler sees //, and -ffile-prefix-map below must match.
TMP_ROOT="${TMPDIR:-/tmp}"; TMP_ROOT="${TMP_ROOT%/}"
WORK="$(mktemp -d "$TMP_ROOT/iris-llama-build.XXXXXX")"
cleanup() {
  if [[ $KEEP_WORK == 1 ]]; then echo "work directory kept: $WORK"; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

# ---- source at exactly LLAMA_COMMIT ------------------------------------------------------
if [[ -n "$SRC" ]]; then
  SRC="$(cd "$SRC" && pwd)"
  head="$(git -C "$SRC" rev-parse HEAD 2>/dev/null)" || die "--src is not a git checkout: $SRC"
  [[ "$head" == "$LLAMA_COMMIT" ]] || die "--src is at $head, PIN wants $LLAMA_COMMIT"
  git -C "$SRC" diff --quiet HEAD -- || die "--src has local changes to tracked files"
  [[ -f "$SRC/include/llama.h" && -f "$SRC/ggml/src/ggml-cpu/ggml-cpu.c" ]] \
    || die "--src is missing files (a sparse checkout?): $SRC"
else
  SRC="$WORK/src"
  echo "→ Fetching llama.cpp $LLAMA_TAG ($LLAMA_COMMIT)…"
  git -c init.defaultBranch=main init -q "$SRC"
  git -C "$SRC" remote add origin https://github.com/ggml-org/llama.cpp.git
  git -C "$SRC" fetch -q --depth 1 --no-tags origin "$LLAMA_COMMIT"
  git -C "$SRC" -c advice.detachedHead=false checkout -q FETCH_HEAD
  head="$(git -C "$SRC" rev-parse HEAD)"
  [[ "$head" == "$LLAMA_COMMIT" ]] || die "fetched $head, PIN wants $LLAMA_COMMIT"
fi

# ---- the pinned headers must be this commit's, byte for byte ------------------------------
# llama.h's whole #include closure (it includes gguf.h too), and the licence.
HEADERS=(include/llama.h ggml/include/ggml.h ggml/include/ggml-alloc.h ggml/include/ggml-backend.h
         ggml/include/ggml-cpu.h ggml/include/ggml-opt.h ggml/include/gguf.h LICENSE)
mismatch=0
for rel in "${HEADERS[@]}"; do
  name="$(basename "$rel")"
  want="$(pin "$(header_key "$name")")"
  got="$(sha256 "$SRC/$rel")"
  if [[ "$got" != "$want" ]]; then
    echo "  $name: $LLAMA_COMMIT has $got, PIN says $want" >&2; mismatch=1
  fi
  if [[ -f "$PINNED_HEADERS_DIR/$name" ]] && [[ "$(sha256 "$PINNED_HEADERS_DIR/$name")" != "$want" ]]; then
    echo "  $name: Sources/CIrisLlama/llama-include differs from PIN" >&2; mismatch=1
  fi
done
[[ $mismatch == 0 ]] || die "pinned headers don't match (see above)"

# ---- configure: the library alone, CPU only -----------------------------------------------
echo "→ Configuring (CPU only, -march=$ARM_ARCH)…"
CMAKE_FLAGS=(
  -G Ninja
  -DCMAKE_BUILD_TYPE=Release
  # Source paths in assert messages read llama.cpp/…, not this Mac's temp folder.
  "-DCMAKE_C_FLAGS=-ffile-prefix-map=$SRC=llama.cpp"
  "-DCMAKE_CXX_FLAGS=-ffile-prefix-map=$SRC=llama.cpp"
  -DBUILD_SHARED_LIBS=ON
  -DCMAKE_OSX_ARCHITECTURES=arm64
  -DCMAKE_OSX_DEPLOYMENT_TARGET=15.0
  -DCMAKE_INSTALL_RPATH=@loader_path
  -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON
  -DLLAMA_BUILD_COMMON=OFF -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_TOOLS=OFF
  -DLLAMA_BUILD_EXAMPLES=OFF -DLLAMA_BUILD_SERVER=OFF -DLLAMA_BUILD_APP=OFF
  -DLLAMA_BUILD_UI=OFF -DLLAMA_USE_PREBUILT_UI=OFF -DLLAMA_CONNECT=OFF
  -DLLAMA_BUILD_MTMD=OFF -DLLAMA_OPENSSL=OFF -DLLAMA_SUBPROCESS=OFF -DLLAMA_LLGUIDANCE=OFF
  -DLLAMA_TOOLS_INSTALL=OFF -DLLAMA_TESTS_INSTALL=OFF
  -DGGML_NATIVE=OFF "-DGGML_CPU_ARM_ARCH=$ARM_ARCH"
  -DGGML_METAL=OFF -DGGML_BLAS=OFF -DGGML_ACCELERATE=OFF -DGGML_OPENMP=OFF -DGGML_RPC=OFF
  -DGGML_BACKEND_DL=OFF -DGGML_CPU_ALL_VARIANTS=OFF -DGGML_CCACHE=OFF
  -DGGML_BUILD_TESTS=OFF -DGGML_BUILD_EXAMPLES=OFF
)
cmake -S "$SRC" -B "$WORK/build" "${CMAKE_FLAGS[@]}" > "$WORK/configure.log" 2>&1 \
  || { tail -n 40 "$WORK/configure.log" >&2; die "cmake configure failed (log above)"; }
grep -E -- '-- +-march=' "$WORK/configure.log" | sed -E 's/^-- +/  ggml-cpu flags: /' || true

echo "→ Building libllama ($JOBS jobs)…"
cmake --build "$WORK/build" --target llama -j "$JOBS" > "$WORK/build.log" 2>&1 \
  || { tail -n 60 "$WORK/build.log" >&2; die "build failed (log above)"; }

# ---- collect, fix names, strip, sign --------------------------------------------------------
STAGE="$WORK/stage"
mkdir -p "$STAGE/lib" "$STAGE/include"
shopt -s nullglob
dylibs=("$WORK/build/bin"/libllama*.dylib "$WORK/build/bin"/libggml*.dylib)
shopt -u nullglob
[[ ${#dylibs[@]} -gt 0 ]] || die "no dylibs in $WORK/build/bin"
cp -P "${dylibs[@]}" "$STAGE/lib/"
for base in libllama libggml libggml-base libggml-cpu; do
  ls "$STAGE/lib/$base".*dylib >/dev/null 2>&1 || die "missing $base in the build"
done

for f in "$STAGE/lib"/*.dylib; do
  [[ -L "$f" ]] && continue
  id="$(otool -D "$f" | sed -n 2p)"
  # The id each dylib was linked with is its compatibility name (libllama.0.dylib); keep it,
  # as @rpath/<name>, so the symlink names keep working for anything that links them.
  install_name_tool -id "@rpath/$(basename "$id")" "$f" 2>/dev/null
  otool -L "$f" | tail -n +2 | awk '{print $1}' | while read -r dep; do
    case "$dep" in
      /usr/lib/*|/System/*|@rpath/*) ;;
      *) install_name_tool -change "$dep" "@rpath/$(basename "$dep")" "$f" 2>/dev/null ;;
    esac
  done
  # Exactly one rpath: the dylib's own folder.
  otool -l "$f" | awk '/cmd LC_RPATH/{getline; getline; print $2}' | while read -r rp; do
    [[ "$rp" == "@loader_path" ]] || install_name_tool -delete_rpath "$rp" "$f" 2>/dev/null
  done
  if ! otool -l "$f" | awk '/cmd LC_RPATH/{getline; getline; print $2}' | grep -qx '@loader_path'; then
    install_name_tool -add_rpath @loader_path "$f" 2>/dev/null
  fi
  strip -x "$f"
  codesign --force --sign - --timestamp=none "$f" 2>/dev/null
done

# Nothing may point back into the build tree or at Homebrew.
for f in "$STAGE/lib"/*.dylib; do
  [[ -L "$f" ]] && continue
  if otool -L "$f" | tail -n +2 | awk '{print $1}' | grep -Ev '^(/usr/lib/|/System/|@rpath/)'; then
    die "$(basename "$f") links something outside the system and @rpath (above)"
  fi
  # (otool's first line is the file's own name.)
  if otool -l "$f" | tail -n +2 | grep -q "$WORK"; then die "$(basename "$f") still names the build directory"; fi
  codesign --verify "$f" 2>/dev/null || die "$(basename "$f") signature doesn't verify"
  if strings -a "$f" | grep -q "$WORK"; then die "$(basename "$f") embeds the build directory's path"; fi
done

for rel in "${HEADERS[@]}"; do
  if [[ "$rel" == LICENSE ]]; then cp "$SRC/LICENSE" "$STAGE/LICENSE"; else cp "$SRC/$rel" "$STAGE/include/"; fi
done

# ---- install ------------------------------------------------------------------------------
total=0
{
  echo "llama.cpp $LLAMA_TAG $LLAMA_COMMIT"
  echo "built $(date -u +%Y-%m-%dT%H:%M:%SZ) on $(sysctl -n machdep.cpu.brand_string) by scripts/llama/build-stripped.sh"
  echo "ggml-cpu -march=$ARM_ARCH"
  echo "cmake ${CMAKE_FLAGS[*]}"
  echo "files:"
  for f in "$STAGE/lib"/*.dylib; do
    if [[ -L "$f" ]]; then
      echo "  $(basename "$f") -> $(readlink "$f")"
    else
      size="$(stat -f %z "$f")"; total=$((total + size))
      echo "  $(basename "$f") $size $(sha256 "$f")"
    fi
  done
  echo "total $total"
} > "$STAGE/BUILD-INFO"

mkdir -p "$(dirname "$OUT")"
rm -rf "$OUT.new"
mv "$STAGE" "$OUT.new"
rm -rf "$OUT"
mv "$OUT.new" "$OUT"

echo "→ Installed into ${OUT#"$ROOT/"}:"
for f in "$OUT/lib"/*.dylib; do
  [[ -L "$f" ]] && continue
  printf '  %-28s %9s bytes\n' "$(basename "$f")" "$(stat -f %z "$f")"
done
awk '/^total /{printf "  total %.2f MB (%d bytes), stripped\n", $2/1000000, $2}' "$OUT/BUILD-INFO"
