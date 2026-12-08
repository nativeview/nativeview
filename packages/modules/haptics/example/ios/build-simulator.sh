#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseUI \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvHapticsShowcase \
  --display-name "NV Haptics" \
  --bundle-id "io.github.nativeview.haptics-showcase" \
  --build-dir "${NV_HAPTICS_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/haptics/apple/Sources/HapticsHybridAbi/include" \
  --include "$REPO_ROOT/packages/modules/haptics/apple/Sources/NativeViewHapticsAppleCore/include"
