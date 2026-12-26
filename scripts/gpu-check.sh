#!/bin/zsh
# Has the Windows engine answer several checks in a row, the way a person uses Iris, and fails when
# its helper stops or a check goes unanswered. /verify can't see any of this: it runs on a Mac, with
# stand-in answers. Iris 0.9.12 to 0.15.1 stopped at the second check on every PC that used its
# graphics card, with every test green, because each of them asked for one word at most.
#
#   scripts/gpu-check.sh [quick] [--rev <commit>]   about 3 minutes, most of it building
#   scripts/gpu-check.sh card [--rev <commit>]      the same on a stand-in graphics card (about 6)
#   scripts/gpu-check.sh mutant                     puts that old fault, and a picker let go too early,
#                                                   in the box's copy: passes only if both are caught
#
# First the way words are picked is changed many times over with nothing decoded in between, as
# cancelled checks do (gpu-check/switches.cpp). Then the helper answers a Fix, waits for a tone to be
# warmed up in the background, answers in that tone, and goes on (gpu-check/session.py).
#
# Runs on the boxes.dev box (scripts/box.sh): real llama.cpp, the real Tiny model, this tree's own
# helper, on Linux. ship.sh runs `quick` when a push changes the engine; windows-beta.yml runs the
# same checks on Windows before a release. Not covered: a real graphics card and its driver.
# Exit: 0 passed, 2 the box can't be used, anything else failed.
set -euo pipefail
cd "$(dirname "$0")/.."
how=quick rev=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    quick|card|mutant) how=$1; shift ;;
    --rev) rev=(--rev "$2"); shift 2 ;;
    *) sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'; exit 64 ;;
  esac
done
exec scripts/box.sh run "${rev[@]}" -- bash scripts/gpu-check/run.sh "$how"
