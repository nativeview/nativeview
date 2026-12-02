#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

DEBUG=0
EXTRA_ARGS=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) DEBUG=1; shift ;;
    -h|--help)
      echo "Usage: ./packages/modules/app-scene/example/macos/run-skia.sh [--debug] [-- <skia-shell args>]"
      exit 0
      ;;
    --) shift; EXTRA_ARGS+=("$@"); break ;;
    *) EXTRA_ARGS+=("$1"); shift ;;
  esac
done

PROFILE_DIR="release"
CARGO_PROFILE_ARGS=(--release)
if [[ "$DEBUG" -eq 1 ]]; then
  PROFILE_DIR="debug"
  CARGO_PROFILE_ARGS=()
fi

echo "==> Building libnve_app_scene_demo.dylib ($PROFILE_DIR)..."
cargo build --manifest-path "$EXAMPLE_DIR/Cargo.toml" --lib "${CARGO_PROFILE_ARGS[@]}"

echo "==> Building nve-skia-shell ($PROFILE_DIR)..."
(cd "$REPO_ROOT" && cargo build --locked -p nve-skia-shell "${CARGO_PROFILE_ARGS[@]}")

EXAMPLE_TARGET_DIR="${CARGO_TARGET_DIR:-$EXAMPLE_DIR/target}"
DEMO_DYLIB="$EXAMPLE_TARGET_DIR/$PROFILE_DIR/libnve_app_scene_demo.dylib"
SKIA_BIN="${CARGO_TARGET_DIR:-$REPO_ROOT/target}/$PROFILE_DIR/nve-skia-shell"

exec "$SKIA_BIN" --presence adaptive --dylib "$DEMO_DYLIB" "${EXTRA_ARGS[@]}"
