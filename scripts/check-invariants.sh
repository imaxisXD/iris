#!/usr/bin/env bash
# Runs Iris's formal Z3 proofs, Swift property/invariant tests, Rust GPUI tests
# (+ --no-default-features), and (when cargo-xwin is installed) Windows MSVC cross-checks.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

echo "→ [1/4] Formal Z3 SMT-LIB2 proofs (40 theorems)…"
python3 Tests/FormalProofs/verify_invariants.py

echo "→ [2/4] Swift unit, bug-history & formal invariant suites…"
if [[ "${1:-}" == "--skip-mlx" ]]; then
  swift test --scratch-path .build/prop-tests --skip "QwenGDNReplayTests|wordTableRowCacheDoesNotCorruptHitEvictedInSameLookup"
else
  swift test --scratch-path .build/prop-tests
fi

echo "→ [3/4] Rust GPUI test suite & --no-default-features check…"
(cd gpui && cargo test && cargo check --no-default-features)

echo "→ [4/4] Windows x86_64-pc-windows-msvc cross-check…"
if command -v cargo-xwin >/dev/null 2>&1; then
  (cd gpui && cargo xwin check --target x86_64-pc-windows-msvc && cargo xwin check --no-default-features --target x86_64-pc-windows-msvc && cargo xwin check --tests --target x86_64-pc-windows-msvc)
else
  echo "  (skipped: cargo-xwin not installed)"
fi

echo "✓ All invariant checks passed."
