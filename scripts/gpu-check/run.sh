#!/usr/bin/env bash
# On the box: builds this tree's helper and has it answer like a person would, several checks in a
# row. What scripts/gpu-check.sh runs; see there.
#   run.sh quick|card|mutant
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); C=${IRIS_GPU_CACHE:-$HOME/.cache/iris-gpu-check}
LIB=$C/llama-$(grep -E '^LLAMA_TAG=' "$HERE/../llama/PIN" | cut -d= -f2)
mkdir -p "$C"
# One at a time: the build and the finished helper are kept between runs, for speed.
exec 9> "$C/lock"; flock 9
F=$HERE/../../Sources/CIrisLlama/iris_llama.cpp
if [ "${1:-quick}" = mutant ]; then
  # Two faults, in this throwaway copy. First: a replaced picker let go before the next decode.
  cp "$F" "$F.early"
  sed -i 's/^    s->backend_retired.reserve(.*/    free_retired_samplers(s);/' "$F.early"
  cmp -s "$F" "$F.early" && { echo "gpu-check: the early-free mutant no longer fits iris_llama.cpp"; exit 1; }
  # Second, the fault of 0.9.12 to 0.15.1 (the same picker installed again), in the helper too. That
  # Iris freed each picker once, as the session ended, so this does too.
  sed -i 's/llama_sampler_clone(pattern)/const_cast<llama_sampler *>(pattern)/; s/llama_sampler_clone(init_smpl)/init_smpl/
    /for (llama_sampler \* old : s->backend_retired)/d; s/, &s->backend_installed}/}/' "$F"
  grep -q 'const_cast<llama_sampler \*>(pattern)' "$F" && ! grep -q 'old : s->backend_retired' "$F" || { echo "gpu-check: the mutant no longer fits iris_llama.cpp"; exit 1; }
fi
bash "$HERE/setup.sh" libs && bash "$HERE/setup.sh" model tiny && bash "$HERE/setup.sh" brain || exit 1
export SWIFT_BACKTRACE=enable=no
O=$(mktemp -d); trap 'rm -rf "$O"' EXIT
say() { python3 -I "$HERE/session.py" --brain "$LIB/iris-brain" --models "$C/gguf" "$@"; }
# switches.cpp built against the given copy of the engine's C++ and the real llama.cpp, then run.
switches() {
  local inc=$HERE/../../Sources/CIrisLlama out=$O/switches-$(basename "$1")
  "$HOME/.local/share/swift-6.3.3/usr/bin/clang++" -std=c++17 -O2 -w -DIRIS_HAVE_LLAMA=1 -DIRIS_GGML_DL=1 \
    -I"$inc/include" -I"$inc/llama-include" -x c++ "$HERE/switches.cpp" "$1" -x none -o "$out" \
    -L"$LIB" -Wl,-rpath,"$LIB" -lllama -lggml -lggml-base -ldl -lpthread || { echo "switches: didn't build"; return 9; }
  IRIS_LLAMA_BACKEND_SAMPLING=force "$out" "$LIB" "$(ls "$C"/gguf/*.gguf | head -n 1)"
}

case "${1:-quick}" in
  quick)
    # Two of the box's four processors each: the same checks with llama.cpp picking the words as on
    # a graphics card, and with Iris picking them. Both must live, and say the same.
    # Other work shares the box, so Iris's own time limits are stretched.
    switches "$F" || { echo "gpu-check: FAILED: changing how words are picked (above)"; exit 1; }
    say --gpu off --picker force --pause 0.3 --warm 60 --env IRIS_LLAMA_TIME_SCALE=5 > "$O/card" 2>&1 & a=$!
    say --gpu off --picker off --pause 0.3 --warm 60 --env IRIS_LLAMA_TIME_SCALE=5 > "$O/plain" 2>&1 & b=$!
    wait $a; ra=$?; wait $b; rb=$?
    echo "== words picked as on a graphics card"; cat "$O/card"
    echo "== words picked by Iris"; cat "$O/plain"
    (( ra == 0 && rb == 0 )) || { echo "gpu-check: FAILED: a check wasn't answered (above)"; exit 1; }
    python3 -I - "$O/card" "$O/plain" <<'P' || exit 1
import json, sys
card, plain = (json.loads(open(f).read().splitlines()[-1])["answers"] for f in sys.argv[1:])
wrong = [k for k in plain if card.get(k) != plain[k]]
for k in wrong:
    print(f"{k}: as on a card {card.get(k)!r}, by Iris {plain[k]!r}")
if wrong or not plain:
    sys.exit("gpu-check: FAILED: the two ways of picking words gave different answers")
P
    ;;
  mutant)
    switches "$F.early" > "$O/early" 2>&1; r=$?; cat "$O/early"
    (( r != 0 && r != 9 )) && grep -q "FAIL.*retired_pickers" "$O/early" || {
      echo "gpu-check: FAILED: a picker let go too early wasn't seen"; exit 1; }
    switches "$F" > "$O/twice" 2>&1; r=$?; cat "$O/twice"
    (( r != 0 && r != 9 )) && grep -q "called twice" "$O/twice" || {
      echo "gpu-check: FAILED: the old fault wasn't seen when changing how words are picked"; exit 1; }
    say --gpu off --picker force --pause 0.3 --warm 60 --steps fix,concise --expect-crash > "$O/mutant" 2>&1; r=$?
    cat "$O/mutant"
    (( r == 0 )) && grep -q "called twice" "$O/mutant" || {
      echo "gpu-check: FAILED: the old fault is back in, and the check didn't see it"; exit 1; } ;;
  card)
    # Everything on a graphics card played by the processor (lavapipe): slow, about a minute a check.
    say --gpu on --picker on --pause 1 --timeout 300 --steps fix,concise,fix2 || {
      echo "gpu-check: FAILED on the stand-in graphics card (above)"; exit 1; } ;;
esac
echo "gpu-check: passed (${1:-quick})"
