#!/usr/bin/env bash
# Builds "Iris.app" into ./build (the GPUI app in gpui/: its UI in Rust, the Swift engine as
# its brain), for update.sh, ship.sh and release.sh alike.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec "$ROOT/gpui/scripts/build-app.sh" --as-iris
