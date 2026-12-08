#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseKit \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvClipboardShowcase \
  --display-name "NV Clipboard" \
  --bundle-id "io.github.nativeview.clipboard-showcase" \
  --build-dir "${NV_CLIPBOARD_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/clipboard/apple/Sources/ClipboardHybridAbi/include" \
  --include "$REPO_ROOT/packages/modules/clipboard/apple/Sources/NativeViewClipboardAppleCore/include" \
  --framework UniformTypeIdentifiers
