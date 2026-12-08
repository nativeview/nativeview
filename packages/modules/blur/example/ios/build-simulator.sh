#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseUI \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvBlurShowcase \
  --display-name "NV Blur" \
  --bundle-id "io.github.nativeview.blur-showcase" \
  --build-dir "${NV_BLUR_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/blur/apple/Sources/NativeViewBlurAppleCore/include" \
  --framework QuartzCore \
  --framework CoreGraphics \
  --framework CoreText
